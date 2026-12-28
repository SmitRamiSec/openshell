# SPDX-License-Identifier: Apache-2.0

# The additional-ca feature and the SPIRE installer both serve HTTPS token
# endpoints on the test host. Only the former also changes supervisor trust.
{ pkgs }:
rec {
  configMap = "openshell-test-additional-ca";
  ca = pkgs.runCommand "openshell-test-additional-ca" {
    inherit configMap;
    nativeBuildInputs = [
      pkgs.openssl
      pkgs.jq
    ];
  } (builtins.readFile ./generate-ca.sh);
  server = {
    extraEnv = [
      {
        name = "SSL_CERT_FILE";
        value = "/etc/${configMap}/ca.crt";
      }
    ];
    extraVolumes = [
      {
        name = configMap;
        configMap.name = configMap;
      }
    ];
    extraVolumeMounts = [
      {
        name = configMap;
        mountPath = "/etc/${configMap}";
        readOnly = true;
      }
    ];
  };
}
