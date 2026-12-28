// SPDX-License-Identifier: Apache-2.0

//! Measures whether the network enforces the workload Pod's egress policy.
//!
//! Kubernetes stores a `NetworkPolicy` whether or not a CNI enforces it, so the
//! stored object proves nothing. The supervisor opens a port that the workload's
//! egress policy never allows, and the sandbox runtime, which shares the
//! workload's Pod network, tries to reach it before any workload code starts.

use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Supervisor port that no workload egress rule allows.
pub const EGRESS_PROBE_PORT: u16 = 5504;

/// Sent on every accepted connection. A proxy in the Pod's network path can
/// accept a connection the network then blocks, so only these bytes prove that
/// the supervisor was reached.
const BANNER: &[u8; 22] = b"openshell-egress-probe";

/// How long an open path may stay open before it counts as unenforced. CNIs
/// that program policies after a Pod starts leave a short initial window.
const PROPAGATION_GRACE: Duration = Duration::from_secs(15);
const RETRY_INTERVAL: Duration = Duration::from_millis(250);
/// Long enough for one retransmitted SYN, so a lost packet does not make a
/// reachable supervisor look unreachable.
const ALLOWED_TIMEOUT: Duration = Duration::from_secs(2);
/// The cost of each launch where the network drops packets silently.
const FORBIDDEN_TIMEOUT: Duration = Duration::from_millis(500);

/// Two ports of one supervisor Pod, distinguished only by the workload's
/// egress policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressProbe {
    /// The control port, which the workload Pod may reach.
    pub allowed: SocketAddr,
    /// An [`EgressProbeListener`], which the workload Pod must not reach.
    pub forbidden: SocketAddr,
}

/// What the sandbox runtime observed from the workload's Pod network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressPolicyEvidence {
    /// The allowed port answered and the forbidden port did not.
    Enforced,
    /// The forbidden port still answered after the propagation grace.
    NotEnforced,
    /// The measurement cannot tell, for example behind a service-mesh proxy.
    Inconclusive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Blocked,
    Reached,
    Unknown,
}

impl EgressProbe {
    /// Measure the policy, waiting out the window before a new Pod's policy
    /// takes effect.
    pub async fn measure(self) -> EgressPolicyEvidence {
        self.measure_within(PROPAGATION_GRACE).await
    }

    pub(crate) async fn measure_within(self, grace: Duration) -> EgressPolicyEvidence {
        let deadline = tokio::time::Instant::now() + grace;
        let mut last = observe(self).await;
        if last != EgressPolicyEvidence::NotEnforced {
            return last;
        }
        // The port was open, so one lost or slow sample is no longer proof that
        // a policy took effect.
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(RETRY_INTERVAL).await;
            let evidence = observe(self).await;
            if evidence == EgressPolicyEvidence::Enforced && last == evidence {
                return evidence;
            }
            last = evidence;
        }
        EgressPolicyEvidence::NotEnforced
    }
}

async fn observe(probe: EgressProbe) -> EgressPolicyEvidence {
    let allowed = tokio::time::timeout(
        ALLOWED_TIMEOUT,
        openshell_core::net::connect_tcp_nodelay_best_effort(probe.allowed),
    );
    if !matches!(allowed.await, Ok(Ok(_))) {
        return EgressPolicyEvidence::Inconclusive;
    }
    // Three at once, so that losing one packet does not look like a policy.
    let attempts = <[Reach; 3]>::from(tokio::join!(
        reach(probe.forbidden),
        reach(probe.forbidden),
        reach(probe.forbidden)
    ));
    if attempts.contains(&Reach::Reached) {
        EgressPolicyEvidence::NotEnforced
    } else if attempts.contains(&Reach::Unknown) {
        EgressPolicyEvidence::Inconclusive
    } else {
        EgressPolicyEvidence::Enforced
    }
}

async fn reach(address: SocketAddr) -> Reach {
    let connect = openshell_core::net::connect_tcp_nodelay_best_effort(address);
    let mut stream = match tokio::time::timeout(FORBIDDEN_TIMEOUT, connect).await {
        Ok(Ok(stream)) => stream,
        Err(_) => return Reach::Blocked,
        Ok(Err(error)) => {
            return match error.kind() {
                ErrorKind::ConnectionRefused
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::PermissionDenied
                | ErrorKind::TimedOut => Reach::Blocked,
                _ => Reach::Unknown,
            };
        }
    };
    let mut banner = [0; BANNER.len()];
    match tokio::time::timeout(FORBIDDEN_TIMEOUT, stream.read_exact(&mut banner)).await {
        Ok(Ok(_)) if &banner == BANNER => Reach::Reached,
        _ => Reach::Unknown,
    }
}

/// The supervisor's forbidden port. Dropping it closes the port.
#[derive(Debug)]
pub struct EgressProbeListener {
    address: SocketAddr,
    accept_task: tokio::task::AbortHandle,
}

impl EgressProbeListener {
    /// Listen on this supervisor Pod's own address.
    pub async fn bind(pod_ip: IpAddr) -> std::io::Result<Self> {
        Self::bind_address(SocketAddr::new(pod_ip, EGRESS_PROBE_PORT)).await
    }

    async fn bind_address(address: SocketAddr) -> std::io::Result<Self> {
        let listener = tokio::net::TcpListener::bind(address).await?;
        let address = listener.local_addr()?;
        let accept_task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    // The banner fits a new socket's send buffer, so this
                    // cannot wait for the peer.
                    Ok((mut stream, _)) => {
                        let _ = stream.write_all(BANNER).await;
                    }
                    Err(_) => tokio::time::sleep(RETRY_INTERVAL).await,
                }
            }
        })
        .abort_handle();
        Ok(Self {
            address,
            accept_task,
        })
    }

    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for EgressProbeListener {
    fn drop(&mut self) {
        self.accept_task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPBACK: SocketAddr = SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0);

    async fn silent_listener() -> (tokio::net::TcpListener, SocketAddr) {
        let listener = tokio::net::TcpListener::bind(LOOPBACK).await.unwrap();
        let address = listener.local_addr().unwrap();
        (listener, address)
    }

    async fn closed_port() -> SocketAddr {
        silent_listener().await.1
    }

    #[tokio::test]
    async fn a_blocked_forbidden_port_proves_enforcement() {
        let (_control, allowed) = silent_listener().await;
        let probe = EgressProbe {
            allowed,
            forbidden: closed_port().await,
        };
        assert_eq!(probe.measure().await, EgressPolicyEvidence::Enforced);
    }

    #[tokio::test]
    async fn a_forbidden_port_that_stays_reachable_is_not_enforced() {
        let (_control, allowed) = silent_listener().await;
        let listener = EgressProbeListener::bind_address(LOOPBACK).await.unwrap();
        let probe = EgressProbe {
            allowed,
            forbidden: listener.address(),
        };
        assert_eq!(
            probe.measure_within(Duration::from_millis(300)).await,
            EgressPolicyEvidence::NotEnforced
        );
    }

    #[tokio::test]
    async fn a_policy_that_takes_effect_during_the_grace_is_enforced() {
        let (_control, allowed) = silent_listener().await;
        let listener = EgressProbeListener::bind_address(LOOPBACK).await.unwrap();
        let probe = EgressProbe {
            allowed,
            forbidden: listener.address(),
        };
        let close = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            drop(listener);
        };
        let (evidence, ()) = tokio::join!(probe.measure(), close);
        assert_eq!(evidence, EgressPolicyEvidence::Enforced);
    }

    #[tokio::test]
    async fn a_port_seen_open_is_not_excused_by_one_missed_sample() {
        let (_control, allowed) = silent_listener().await;
        let listener = tokio::net::TcpListener::bind(LOOPBACK).await.unwrap();
        let forbidden = listener.local_addr().unwrap();
        // Answers the first sample, then closes without the banner.
        let answered = async {
            for index in 0.. {
                let (mut stream, _) = listener.accept().await.unwrap();
                if index < 3 {
                    stream.write_all(BANNER).await.unwrap();
                }
            }
        };
        let probe = EgressProbe { allowed, forbidden };
        let evidence = tokio::select! {
            evidence = probe.measure_within(Duration::from_secs(1)) => evidence,
            () = answered => unreachable!("the listener never stops"),
        };
        assert_eq!(evidence, EgressPolicyEvidence::NotEnforced);
    }

    #[tokio::test]
    async fn an_unreachable_allowed_port_is_inconclusive() {
        let probe = EgressProbe {
            allowed: closed_port().await,
            forbidden: closed_port().await,
        };
        assert_eq!(probe.measure().await, EgressPolicyEvidence::Inconclusive);
    }

    #[tokio::test]
    async fn a_proxy_that_accepts_for_the_supervisor_is_inconclusive() {
        let (_control, allowed) = silent_listener().await;
        let (_proxy, forbidden) = silent_listener().await;
        let probe = EgressProbe { allowed, forbidden };
        assert_eq!(probe.measure().await, EgressPolicyEvidence::Inconclusive);
    }
}
