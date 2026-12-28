# SPDX-License-Identifier: Apache-2.0

name:
let
  images = builtins.fromJSON (builtins.readFile ../workload/images.json);
  image = builtins.head (builtins.filter (entry: entry.name == name) images);
  key = builtins.replaceStrings [ "-" ] [ "_" ] name;
in
{
  inputs."openshell_workload_${key}" = "images/openshell-e2e-${name}-dev.tar";
  vars."openshell_k3s_test_env_${image.override}" = "openshell/e2e-${name}:dev";
}
