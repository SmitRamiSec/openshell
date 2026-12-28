# SPDX-License-Identifier: Apache-2.0

{ lib }:
let
  # Docker contexts are relative to the checkout root.
  images = {
    python = {
      context = "tests/workload";
      buildArgs.PYTHON_VERSION = lib.trim (builtins.readFile ../../.python-version);
    };
    mcp-conformance.context = "tests/suites/features/mcp-conformance/image";
  };
in
lib.mapAttrs (
  name: image:
  let
    key = lib.replaceStrings [ "-" ] [ "_" ] name;
  in
  assert builtins.match "[a-z0-9]+(-[a-z0-9]+)*" name != null;
  image
  // {
    inherit key;
    override = "OPENSHELL_TEST_${lib.toUpper key}_IMAGE";
    local = "openshell/e2e-${name}:dev";
    remote = "ghcr.io/ai-openshell/openshell/e2e-${name}";
    archive = "images/openshell-e2e-${name}-dev.tar";
  }
) images
