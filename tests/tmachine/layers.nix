# SPDX-License-Identifier: Apache-2.0

# Declarative Nix-built PAX file layers (.tar.zst) and read-only ext4 inputs
# disks for tmachine environments. File layers build offline on both
# x86_64-linux and aarch64-darwin without booting a VM or requiring root.
# Package-manager layers are in packages.nix.
{
  pkgs,
  guestInputs,
}:

let
  lib = pkgs.lib;

  unit =
    {
      name,
      text ? null,
      source ? "/etc/systemd/system/${name}",
      wantedBy ? [ ],
      requiredBy ? [ ],
    }:
    {
      files = lib.optional (text != null) {
        path = "etc/systemd/system/${name}";
        content = text;
        mode = "0644";
      };
      symlinks =
        map (target: {
          path = "etc/systemd/system/${target}.wants/${name}";
          target = source;
        }) wantedBy
        ++ map (target: {
          path = "etc/systemd/system/${target}.requires/${name}";
          target = source;
        }) requiredBy;
    };

  # Owner-1000 directories from home/tmachine down to `path`, for dirs.
  homeDirs =
    path:
    let
      parts = lib.splitString "/" (lib.removePrefix "home/tmachine/" path);
    in
    lib.genList (i: {
      path = "home/tmachine/" + lib.concatStringsSep "/" (lib.take (i + 1) parts);
      uid = 1000;
      gid = 1000;
    }) (lib.length parts);

  mkLayer =
    {
      name,
      files ? [ ],
      dirs ? [ ],
      symlinks ? [ ],
      units ? [ ],
      nativeBuildInputs ? [ ],
      extraBuild ? "",
    }:
    let
      check =
        kind: fields: item:
        let
          unknown = lib.subtractLists fields (builtins.attrNames item);
        in
        if unknown != [ ] then
          throw "layer ${name}: unknown ${kind}.${builtins.head unknown}"
        else if kind == "files" && (item ? src) == (item ? content) then
          throw "layer ${name}: ${item.path} needs exactly one of src or content"
        else
          item;
      owner = [
        "path"
        "uid"
        "gid"
      ];
      metadata = owner ++ [
        "mode"
        "xattrs"
      ];
      checkedUnits = map (check "units" [
        "files"
        "symlinks"
      ]) units;
      spec = {
        dirs = map (check "dirs" metadata) dirs;
        files = map (check "files" (
          metadata
          ++ [
            "src"
            "content"
          ]
        )) (files ++ lib.concatMap (u: u.files or [ ]) checkedUnits);
        symlinks = map (check "symlinks" (owner ++ [ "target" ])) (
          symlinks ++ lib.concatMap (u: u.symlinks or [ ]) checkedUnits
        );
      };
      specFile = pkgs.writeText "tmachine-layer-${name}-spec.json" (builtins.toJSON spec);
    in
    pkgs.runCommand "tmachine-layer-${name}.tar.zst"
      {
        # Caller inputs first, so a python3 with extra packages wins.
        nativeBuildInputs = nativeBuildInputs ++ [
          pkgs.python3
          pkgs.zstd
        ];
      }
      ''
        ${extraBuild}
        python3 ${./scripts/build-layer.py} --spec "${specFile}" --output "$out"
      '';

  # Compress once per image, independent of its destination and companions.
  inputFile =
    image:
    if image.zstd or false then
      pkgs.runCommand "tmachine-inputs-image.zst" { nativeBuildInputs = [ pkgs.zstd ]; } ''
        zstd -T0 -3 -q -c ${image.src} > "$out"
      ''
    else
      image.src;

  gatewayOverrideFile = name: body: {
    path = "etc/openshell-test/gateway-overrides.d/${name}.toml";
    content = "[openshell]\nversion = 2\n\n${body}";
    mode = "0644";
  };

  # The container runtime a base layer provides, as an Ansible local fact
  # (ansible_local.tmachine) for the Layer 2 installers.
  runtimeFact = runtime: {
    path = "etc/ansible/facts.d/tmachine.fact";
    content = builtins.toJSON runtime + "\n";
  };

  # Lets a fixture container use a host path the layer ships. Layer paths
  # with a label keep it; the boot-time relabel skips them.
  containerFile = {
    xattrs."security.selinux" = "system_u:object_r:container_file_t:s0";
  };

  testEnvFile = name: vars: {
    path = "etc/openshell-test/env.d/${name}.env";
    content = lib.concatStrings (lib.mapAttrsToList (k: v: "${k}=${v}\n") vars);
    mode = "0600";
    uid = 1000;
    gid = 1000;
  };

  boot = import ./boot.nix {
    inherit
      pkgs
      guestInputs
      unit
      testEnvFile
      ;
    inherit mkLayer;
  };
  # Both ExecStart and Quadlet's word lists accept double-quoted C escapes.
  # The resulting systemd command still expands variables and specifiers.
  quoteWord = value: builtins.toJSON (lib.replaceStrings [ "$" "%" ] [ "$$" "%%" ] value);
  docker = import ./runtimes/docker.nix {
    inherit quoteWord;
    inherit
      lib
      unit
      mkLayer
      runtimeFact
      testEnvFile
      ;
  };
  podman = import ./runtimes/podman.nix {
    inherit quoteWord;
    inherit
      lib
      mkLayer
      unit
      homeDirs
      runtimeFact
      testEnvFile
      ;
  };
  k3s = import ./runtimes/k3s.nix {
    inherit
      pkgs
      guestInputs
      mkLayer
      unit
      testEnvFile
      ;
  };
in
{
  inherit
    mkLayer
    inputFile
    homeDirs
    containerFile
    gatewayOverrideFile
    testEnvFile
    unit
    ;
  inherit boot;
  inherit (podman) basePodmanRootful basePodmanRootless;
  inherit (k3s) baseK3s k3sImages;
  inherit (docker) baseDocker;
  applyFeature = import ./apply-feature.nix {
    inherit pkgs mkLayer;
    fixtures = {
      docker = docker.dockerFixture;
      podman = podman.podmanFixture;
    };
    k3sFixture = k3s.fixture;
  };
}
