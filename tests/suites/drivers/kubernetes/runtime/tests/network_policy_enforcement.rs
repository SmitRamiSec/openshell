// SPDX-License-Identifier: Apache-2.0

//! A sandbox does not start while its workload Pod can reach what its
//! `NetworkPolicy` must block, and starts again once that is fixed.
//!
//! An extra policy that opens the egress of this test's own sandbox stands in
//! for a CNI that enforces nothing: both leave the workload Pod's egress open.

use k8s_openapi::api::core::v1::Pod;
use k8s_openapi::api::networking::v1::NetworkPolicy;
use kube_support::kube::Api;
use kube_support::kube::api::PostParams;
use kube_support::{Cluster, KubeResultExt as _, delete_ignoring_missing, k8s_openapi};
use serde_json::json;
use testkit::Context;

fn main() -> std::process::ExitCode {
    testkit::main()
}

/// A stopped sandbox whose Pod egress was opened fails to start with reason
/// `NetworkPolicyNotEnforced`, and starts once the extra policy is gone.
#[testkit::test]
async fn sandbox_with_open_egress_does_not_start(cx: &mut Context) -> testkit::Result {
    cx.expect_compute_driver("kubernetes").await?;
    let cluster = Cluster::from_env().await?;
    let sandbox = cx.sandbox("open").create_ready().await?;
    let id = sandbox.id().to_ascii_lowercase();
    let pods: Api<Pod> = cluster.api();
    let supervisor = pods
        .get_opt(&format!("os-supervisor-{id}"))
        .await
        .kube_context("look up the sandbox's supervisor Pod")?;
    if supervisor.is_none() {
        // Only dedicated supervisors measure the workload's egress.
        return Ok(());
    }
    sandbox.stop().await?;

    let name = cx.name("open-egress");
    let policies: Api<NetworkPolicy> = cluster.api();
    let policy: NetworkPolicy = serde_json::from_value(json!({
        "metadata": {"name": name},
        "spec": {
            "podSelector": {"matchLabels": {"openshell.ai/boundary-pair": id}},
            "policyTypes": ["Egress"],
            "egress": [{}],
        },
    }))
    .expect("valid NetworkPolicy");
    let (cleanup_api, cleanup_name) = (policies.clone(), name.clone());
    cx.on_cleanup(format!("delete NetworkPolicy {name}"), async move || {
        delete_ignoring_missing(&cleanup_api, &cleanup_name).await
    });
    policies
        .create(&PostParams::default(), &policy)
        .await
        .kube_context(format!("create NetworkPolicy {name}"))?;

    testkit::ensure!(
        sandbox.start().await.is_err(),
        "the sandbox became Ready although its Pod can reach a blocked port"
    );
    let status = sandbox.get_json().await?;
    let reason = status["conditions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|condition| condition["type"] == "Ready")
        .map(|condition| &condition["reason"]);
    testkit::ensure!(
        reason.is_some_and(|reason| reason == "NetworkPolicyNotEnforced"),
        "the status should name the unenforced policy: {status}"
    );

    delete_ignoring_missing(&policies, &name).await?;
    sandbox.stop().await?;
    sandbox.start().await?;
    Ok(())
}
