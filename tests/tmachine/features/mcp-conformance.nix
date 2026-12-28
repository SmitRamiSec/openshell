# SPDX-License-Identifier: Apache-2.0

# The MCP conformance image in k3s and the upstream runner on the host, for
# the mcp-conformance suite.
{ tmachineLib, ... }:
let
  workload = tmachineLib.k3sWorkload "mcp-conformance";
in
{
  name = "mcp-conformance";
  k3s.install = {
    playbooks = [ "${tmachineLib.ansible}/playbooks/mcp-conformance.yaml" ];
    inherit (workload) vars;
    inputs = workload.inputs // {
      mcp_conformance_runner = "test-fixtures/mcp-conformance-runner.tar.gz";
    };
  };
}
