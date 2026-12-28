# SPDX-License-Identifier: Apache-2.0

{ pkgs, tmachineLib, ... }:
let
  tls = pkgs.runCommand "app-listener-tls" {
    nativeBuildInputs = [
      pkgs.openssl
      pkgs.jq
    ];
  } (builtins.readFile ./generate.sh);
  ca = "etc/openshell-test/app-listener-ca.crt";
in
{
  name = "app-listener-tls";
  k3s = {
    namespace = "openshell";
    manifests = [ "${tls}/secret.json" ];
    setup = pkgs.writeText "wait-app-listener-tls" ''
      #!/bin/sh
      exec k3s kubectl -n openshell wait --for=create secret/openshell-app-tls --timeout=60s
    '';
    files = [
      {
        path = ca;
        src = "${tls}/ca.crt";
        mode = "0644";
      }
      (tmachineLib.testEnvFile "app-listener-tls" {
        OPENSHELL_TEST_APP_LISTENER_CA = "/${ca}";
      })
    ];
  };
}
