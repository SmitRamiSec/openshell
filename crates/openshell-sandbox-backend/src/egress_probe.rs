// SPDX-License-Identifier: Apache-2.0

//! Observes whether the network enforces the workload Pod's egress policy.
//!
//! Kubernetes stores a `NetworkPolicy` whether or not a CNI enforces it, so the
//! stored object proves nothing. The supervisor opens two ports that one ingress
//! rule admits. The workload's egress policy allows only the first, so the
//! sandbox runtime, which shares the workload's Pod network, must reach that
//! port and must not reach the second.
//!
//! Both ports serve TCP and UDP. A service mesh captures TCP inside the Pod and
//! can answer for a peer the network blocks, but it leaves UDP alone. Some node
//! firewalls pass only TCP between nodes. Either protocol is enough to decide.

use std::future::Future;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use openshell_core::driver_utils::NetworkPolicyRefusal;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, UdpSocket};
use tokio::task::JoinSet;
use tokio::time::timeout;

/// Supervisor port that the workload's egress policy allows.
pub const ALLOWED_PORT: u16 = 5504;
/// Supervisor port that no workload egress rule allows.
pub const FORBIDDEN_PORT: u16 = 5505;

/// The only thing either port says. Request and answer have the same size, so
/// the UDP side cannot amplify traffic.
const TOKEN: &[u8; 22] = b"openshell-egress-probe";

/// How long either port may take to answer. It is the same for both, so a slow
/// network cannot make an open port look blocked. Every launch pays it where the
/// network drops packets silently.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(250);
const DATAGRAM_INTERVAL: Duration = Duration::from_millis(50);
const ACCEPT_ERROR_DELAY: Duration = Duration::from_millis(250);

/// The two supervisor ports, as the runtime addresses them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressProbe {
    pub allowed: SocketAddr,
    pub forbidden: SocketAddr,
}

/// What one look at both ports shows over one protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressPath {
    /// The allowed port did not answer, so nothing follows about the other.
    Unknown,
    /// Only the allowed port answered.
    Silent,
    /// The allowed port answered, and the network refused the forbidden one.
    Refused,
    /// The forbidden port answered.
    Open,
}

/// One look at both ports over both protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EgressObservation {
    pub tcp: EgressPath,
    pub udp: EgressPath,
}

/// What the observations so far prove about one protocol.
#[derive(Clone, Copy, Debug, Default)]
struct PathHistory {
    /// The forbidden port answered, and nothing has shown it blocked since.
    open: bool,
    /// The last observation was silence. A lost packet looks the same, so it
    /// counts only when repeated.
    silent: bool,
    blocked: bool,
}

impl PathHistory {
    fn record(&mut self, path: EgressPath) {
        self.blocked = match path {
            EgressPath::Refused => true,
            EgressPath::Silent => self.blocked || self.silent,
            EgressPath::Unknown => self.blocked,
            EgressPath::Open => false,
        };
        self.silent = path == EgressPath::Silent;
        self.open = path == EgressPath::Open || (self.open && !self.blocked);
    }

    const fn is_undecided(self) -> bool {
        !self.blocked && (self.open || self.silent)
    }
}

/// Decides from a sequence of observations whether a launch may go on.
#[derive(Clone, Copy, Debug, Default)]
pub struct EgressVerdict {
    tcp: PathHistory,
    udp: PathHistory,
}

impl EgressVerdict {
    /// Record one observation. Returns whether the policy is now known to be
    /// enforced: at least one protocol is blocked, and the other is blocked too
    /// or was never measurable.
    pub fn record(&mut self, observation: EgressObservation) -> bool {
        self.tcp.record(observation.tcp);
        self.udp.record(observation.udp);
        (self.tcp.blocked || self.udp.blocked)
            && !self.tcp.is_undecided()
            && !self.udp.is_undecided()
    }

    /// Why to refuse the launch when no time is left for more observations.
    #[must_use]
    pub const fn refusal(&self) -> NetworkPolicyRefusal {
        if self.tcp.open || self.udp.open {
            NetworkPolicyRefusal::NotEnforced
        } else {
            NetworkPolicyRefusal::Unverified
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Answered,
    Refused,
    Silent,
    /// Something accepted the connection, but not provably the supervisor.
    Unclear,
}

/// Try both ports once from this process's network.
pub async fn observe(probe: EgressProbe) -> EgressObservation {
    let (tcp, udp) = tokio::join!(
        observe_path(probe, reach_tcp),
        observe_path(probe, reach_udp)
    );
    EgressObservation { tcp, udp }
}

async fn observe_path<F: Future<Output = Reach>>(
    probe: EgressProbe,
    reach: impl Fn(SocketAddr) -> F,
) -> EgressPath {
    // The allowed port comes first. Its answer shows that the supervisor's node
    // already admits this Pod, and one rule admits both ports.
    let allowed = reach(probe.allowed).await;
    match (allowed, reach(probe.forbidden).await) {
        (_, Reach::Answered) => EgressPath::Open,
        (Reach::Answered, Reach::Refused) => EgressPath::Refused,
        (Reach::Answered, Reach::Silent) => EgressPath::Silent,
        _ => EgressPath::Unknown,
    }
}

async fn reach_tcp(address: SocketAddr) -> Reach {
    let connect = openshell_core::net::connect_tcp_nodelay_best_effort(address);
    let mut stream = match timeout(ANSWER_TIMEOUT, connect).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => return failure(&error),
        Err(_) => return Reach::Silent,
    };
    let mut answer = [0; TOKEN.len()];
    match timeout(ANSWER_TIMEOUT, stream.read_exact(&mut answer)).await {
        Ok(Ok(_)) if &answer == TOKEN => Reach::Answered,
        _ => Reach::Unclear,
    }
}

async fn reach_udp(address: SocketAddr) -> Reach {
    let any = if address.is_ipv6() {
        IpAddr::V6(Ipv6Addr::UNSPECIFIED)
    } else {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    };
    let exchange = async {
        let socket = UdpSocket::bind((any, 0)).await?;
        socket.connect(address).await?;
        let mut answer = [0; TOKEN.len()];
        loop {
            socket.send(TOKEN).await?;
            if let Ok(received) = timeout(DATAGRAM_INTERVAL, socket.recv(&mut answer)).await {
                let answered = received? == TOKEN.len() && &answer == TOKEN;
                return Ok(if answered {
                    Reach::Answered
                } else {
                    Reach::Unclear
                });
            }
        }
    };
    match timeout(ANSWER_TIMEOUT, exchange).await {
        Ok(Ok(reach)) => reach,
        Ok(Err(error)) => failure(&error),
        Err(_) => Reach::Silent,
    }
}

fn failure(error: &std::io::Error) -> Reach {
    match error.kind() {
        ErrorKind::ConnectionRefused
        | ErrorKind::HostUnreachable
        | ErrorKind::NetworkUnreachable
        | ErrorKind::PermissionDenied => Reach::Refused,
        ErrorKind::TimedOut => Reach::Silent,
        _ => Reach::Unclear,
    }
}

/// The supervisor's two ports. Dropping it closes them.
#[derive(Debug)]
pub struct EgressProbeListener {
    probe: EgressProbe,
    _tasks: JoinSet<()>,
}

impl EgressProbeListener {
    /// Open both ports on this supervisor Pod's own address.
    pub async fn open(pod_ip: IpAddr) -> std::io::Result<Self> {
        Self::open_at(EgressProbe {
            allowed: SocketAddr::new(pod_ip, ALLOWED_PORT),
            forbidden: SocketAddr::new(pod_ip, FORBIDDEN_PORT),
        })
        .await
    }

    async fn open_at(probe: EgressProbe) -> std::io::Result<Self> {
        let mut tasks = JoinSet::new();
        for address in [probe.allowed, probe.forbidden] {
            tasks.spawn(answer_tcp(TcpListener::bind(address).await?));
            tasks.spawn(answer_udp(UdpSocket::bind(address).await?));
        }
        Ok(Self {
            probe,
            _tasks: tasks,
        })
    }

    #[must_use]
    pub const fn probe(&self) -> EgressProbe {
        self.probe
    }
}

async fn answer_tcp(listener: TcpListener) {
    loop {
        match listener.accept().await {
            // The token fits a new socket's send buffer, so this cannot wait
            // for the peer.
            Ok((mut stream, _)) => {
                let _ = stream.write_all(TOKEN).await;
            }
            Err(_) => tokio::time::sleep(ACCEPT_ERROR_DELAY).await,
        }
    }
}

async fn answer_udp(socket: UdpSocket) {
    // One byte more than the token, so a longer datagram does not match it.
    let mut request = [0; TOKEN.len() + 1];
    loop {
        match socket.recv_from(&mut request).await {
            Ok((length, peer)) if request[..length] == TOKEN[..] => {
                let _ = socket.send_to(TOKEN, peer).await;
            }
            Ok(_) => {}
            Err(_) => tokio::time::sleep(ACCEPT_ERROR_DELAY).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EgressPath::{Open, Refused, Silent, Unknown};
    use super::*;

    fn verdict(observations: &[(EgressPath, EgressPath)]) -> Result<usize, NetworkPolicyRefusal> {
        let mut verdict = EgressVerdict::default();
        for (index, (tcp, udp)) in observations.iter().enumerate() {
            if verdict.record(EgressObservation {
                tcp: *tcp,
                udp: *udp,
            }) {
                return Ok(index + 1);
            }
        }
        Err(verdict.refusal())
    }

    #[test]
    fn a_launch_goes_on_only_when_no_protocol_may_still_be_open() {
        use NetworkPolicyRefusal::{NotEnforced, Unverified};
        for (observations, expected) in [
            // A refusal is proof. Silence must repeat.
            (vec![(Refused, Refused)], Ok(1)),
            (vec![(Silent, Silent), (Silent, Silent)], Ok(2)),
            (vec![(Silent, Refused), (Silent, Refused)], Ok(2)),
            // One protocol is enough when the other cannot be measured.
            (vec![(Unknown, Refused)], Ok(1)),
            (vec![(Silent, Unknown), (Silent, Unknown)], Ok(2)),
            // The policy takes effect while the launch waits.
            (vec![(Open, Open), (Refused, Refused)], Ok(2)),
            (vec![(Unknown, Unknown), (Refused, Refused)], Ok(2)),
            // One protocol must not hide that the other was open.
            (vec![(Open, Open), (Silent, Refused)], Err(NotEnforced)),
            (vec![(Open, Open), (Unknown, Refused)], Err(NotEnforced)),
            (
                vec![(Open, Refused), (Silent, Refused), (Unknown, Refused)],
                Err(NotEnforced),
            ),
            (
                vec![(Open, Refused), (Silent, Refused), (Silent, Refused)],
                Ok(3),
            ),
            (vec![(Refused, Unknown), (Open, Unknown)], Ok(1)),
            (vec![(Silent, Unknown), (Open, Unknown)], Err(NotEnforced)),
            // Nothing was proven either way.
            (vec![(Unknown, Unknown); 5], Err(Unverified)),
            (vec![(Silent, Unknown), (Unknown, Silent)], Err(Unverified)),
            (vec![], Err(Unverified)),
        ] {
            assert_eq!(verdict(&observations), expected, "{observations:?}");
        }
    }

    #[cfg(target_os = "linux")]
    mod sockets {
        use super::*;

        /// The ports are fixed, so every test needs a loopback address of its
        /// own.
        fn address(host: u8) -> IpAddr {
            IpAddr::from([127, 69, 17, host])
        }

        #[tokio::test]
        async fn an_unblocked_forbidden_port_is_open_over_both_protocols() {
            let listener = EgressProbeListener::open(address(1)).await.unwrap();
            assert_eq!(
                observe(listener.probe()).await,
                EgressObservation {
                    tcp: Open,
                    udp: Open
                }
            );
        }

        #[tokio::test]
        async fn a_refused_forbidden_port_is_told_from_an_unreachable_supervisor() {
            let listener = EgressProbeListener::open(address(2)).await.unwrap();
            let allowed = listener.probe().allowed;
            let closed = SocketAddr::new(address(3), FORBIDDEN_PORT);
            for (allowed, path) in [(allowed, Refused), (closed, Unknown)] {
                assert_eq!(
                    observe(EgressProbe {
                        allowed,
                        forbidden: closed
                    })
                    .await,
                    EgressObservation {
                        tcp: path,
                        udp: path
                    }
                );
            }
        }

        #[tokio::test]
        async fn a_proxy_that_accepts_for_the_supervisor_proves_nothing() {
            let proxy = TcpListener::bind((address(4), FORBIDDEN_PORT))
                .await
                .unwrap();
            let ignored = UdpSocket::bind((address(4), FORBIDDEN_PORT)).await.unwrap();
            let listener = EgressProbeListener::open(address(5)).await.unwrap();
            let observation = observe(EgressProbe {
                allowed: listener.probe().allowed,
                forbidden: proxy.local_addr().unwrap(),
            })
            .await;
            assert_eq!(
                observation,
                EgressObservation {
                    tcp: Unknown,
                    udp: Silent
                }
            );
            drop(ignored);
        }

        #[tokio::test]
        async fn dropping_the_listener_closes_its_ports() {
            let listener = EgressProbeListener::open(address(6)).await.unwrap();
            let probe = listener.probe();
            drop(listener);
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(
                observe(probe).await,
                EgressObservation {
                    tcp: Unknown,
                    udp: Unknown
                }
            );
        }
    }
}
