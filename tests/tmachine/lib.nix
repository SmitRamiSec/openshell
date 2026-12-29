# SPDX-License-Identifier: Apache-2.0

# The tmachine Nix library: what another repository needs to define its own
# tmachine environments and wrappers. The flake exports it as
# `lib.<system>.tmachine`; core's own environments and wrappers
# (config.nix) are built with it too.
{
  pkgs,
  qemu,
  images,
  assemble,
  inputFile,
  applyFeature,
  tmachine,
  testRunnerUnwrapped,
}:

rec {
  # Core's Ansible tree. Installers and testsuites name playbooks in it as
  # "${ansible}/playbooks/<playbook>.yaml". Its ansible.cfg finds the
  # inventory and roles next to itself, in the store.
  ansible = ./ansible;

  # An environment: a base plus features.
  #
  # - base: one of `bases`, or the same shape: `machine` ("ubuntu" or
  #   "fedora"), `layers` (file layers), and optional `runtime` ("docker",
  #   "podman", "k3s"), `rootless` and `images` (for the inputs disk).
  # - features: feature attrsets (`features`, or your own; see
  #   README.md, Adding a feature, for the fields); nested lists are flattened.
  #   A feature that can't run on the base fails here, naming both.
  # - install: an optional hook ({ playbooks; inputs; vars; }) run when
  #   OpenShell is installed, merged with the features' hooks.
  #
  # `disk` is the environment manifest. Nix retains its store references;
  # the launcher packs them into boot media when they're needed.
  mkEnvironment =
    {
      name,
      base,
      features ? [ ],
      install ? null,
    }:
    let
      lib = pkgs.lib;
      image = images.${base.machine};
      target = {
        runtime = base.runtime or null;
        rootless = base.rootless or false;
      };
      # Nested features and installers can request the same prerequisite.
      # Compare the selected implementations, including their install hooks.
      applied = lib.foldl' (
        acc: declaration:
        let
          feature = applyFeature declaration target;
          previous = lib.findFirst (other: other.name == feature.name) null acc;
        in
        if previous == null then
          acc ++ [ feature ]
        else if previous == feature then
          acc
        else
          throw "environment ${name}: conflicting definitions of feature ${feature.name}"
      ) [ ] (lib.flatten features);
      checkFields =
        kind: fields: item:
        let
          unknown = lib.subtractLists fields (builtins.attrNames item);
        in
        if unknown == [ ] then
          item
        else
          throw "environment ${name}: unknown ${kind}.${builtins.head unknown}";
      checkImage = checkFields "images" [
        "path"
        "src"
        "zstd"
      ];
      invalidPart = part: part == "" || part == "." || part == "..";
      # k3s implementations give OpenShell's chart values in their own files,
      # and Helm keeps only the last value at a path (a list is replaced
      # whole), so two features must not set the same path. Merge trees whose
      # leaves name the feature, failing where both sides have a leaf.
      helmOwners =
        let
          owner =
            tree: if builtins.isString tree then tree else lib.head (lib.collect builtins.isString tree);
          claim =
            path: taken: new:
            lib.foldl' (
              acc: key:
              if !(acc ? ${key}) then
                acc // { ${key} = new.${key}; }
              else if builtins.isAttrs acc.${key} && builtins.isAttrs new.${key} then
                acc // { ${key} = claim (path ++ [ key ]) acc.${key} new.${key}; }
              else
                throw "environment ${name}: ${owner acc.${key}} and ${owner new.${key}} both set Helm value ${
                  lib.concatStringsSep "." (path ++ [ key ])
                }"
            ) taken (builtins.attrNames new);
        in
        lib.foldl' (
          taken: a:
          claim [ ] taken (
            lib.mapAttrsRecursiveCond (value: !lib.isDerivation value) (_: _: a.name) a.helmValues
          )
        ) { } applied;
      # One entry per path; the same path from two layers must be the same
      # file.
      imageList = lib.foldl' (
        acc: imageEntry:
        let
          entry = checkImage imageEntry;
          seen = lib.findFirst (other: other.path == entry.path) null acc;
        in
        if lib.any invalidPart (lib.splitString "/" entry.path) then
          throw "environment ${name}: expected a canonical relative inputs path, got ${entry.path}"
        else if seen == null then
          acc ++ [ entry ]
        else if
          toString seen.src == toString entry.src && (seen.zstd or false) == (entry.zstd or false)
        then
          acc
        else
          throw "environment ${name}: two features put different files at ${entry.path} on the inputs disk"
      ) [ ] (base.images or [ ] ++ lib.concatMap (a: a.images or [ ]) applied);
      parts = {
        layers = base.layers ++ lib.concatMap (a: a.layers) applied;
        inputs = lib.listToAttrs (map (entry: lib.nameValuePair entry.path (inputFile entry)) imageList);
      };
      manifest = builtins.toJSON (parts // { inherit image; });
      checkHook = checkFields "install" [
        "playbooks"
        "inputs"
        "vars"
      ];
      hooks = map checkHook (
        lib.filter (hook: hook != null) ([ install ] ++ map (a: a.install or null) applied)
      );
      mergeHookValues =
        field:
        lib.zipAttrsWith (
          key: values:
          let
            first = builtins.head values;
            rest = builtins.tail values;
          in
          if !lib.all (v: builtins.toJSON v == builtins.toJSON first) rest then
            throw "environment ${name}: conflicting install.${field}.${key}"
          else if field == "inputs" && rest != [ ] then
            # Equal filenames can carry different Nix store dependencies.
            lib.foldl' (path: v: builtins.appendContext path (builtins.getContext "${v}")) "${first}" rest
          else
            first
        ) (map (hook: hook.${field} or { }) hooks);
      mergedInstall = {
        playbooks = lib.concatMap (hook: hook.playbooks or [ ]) hooks;
        inputs = mergeHookValues "inputs";
        vars = mergeHookValues "vars";
      };
    in
    builtins.deepSeq [ helmOwners mergedInstall.inputs ] (
      builtins.deepSeq mergedInstall.vars (
        {
          inherit name parts;
          fingerprint = builtins.hashString "sha256" (builtins.unsafeDiscardStringContext manifest);
          withFeatures =
            extra:
            mkEnvironment {
              inherit name base install;
              features = features ++ extra;
            };
          # Keep manifests referencing local image archives out of Cachix.
          disk = pkgs.writeTextFile {
            name = "tmachine-env-${name}";
            destination = "/environment.json";
            text = manifest;
          };
        }
        // lib.optionalAttrs (hooks != [ ]) { install = mergedInstall; }
      )
    );

  # A repository's tmachine: its config and the `tmachine` and
  # `openshell-test-runner` wrappers.
  #
  # - environments: a list of `mkEnvironment` results. The flake must also
  #   expose them as `legacyPackages.<system>.${envsAttr}` (`environments`
  #   below), which the wrappers build on demand, so a job fetches only the
  #   environment it runs.
  # - installers, testsuites: lists of { name; playbooks; inputs; vars; }
  #   (`vars` is optional; installers may add `features` and testsuites may
  #   set `interactive`). Playbooks are
  #   store paths. Both maps become Ansible extra-vars: `inputs` are files,
  #   store paths or paths relative to the artifacts directory
  #   (TMACHINE_ARTIFACTS, `<repository root>/artifacts` by default), and a
  #   missing one is an error; `vars` are literal values, passed as they are.
  #
  # The wrappers run from the repository's checkout (they use its root to
  # find the flake and the artifacts) and need `nix` on PATH, as under
  # `nix run`.
  mkTmachine =
    {
      environments,
      installers,
      testsuites,
      envsAttr ? "tmachine-envs",
      name ? "tmachine",
    }:
    let
      lib = pkgs.lib;
      byName = items: f: lib.listToAttrs (map (item: lib.nameValuePair item.name (f item)) items);
      # Validate the selected features together, but only retain the added
      # pieces. For example, IPv4 and IPv6 HA share one PostgreSQL output.
      additions =
        env: installer:
        let
          combined = env.withFeatures (installer.features or [ ]);
        in
        pkgs.writeTextFile {
          name = "tmachine-env-additions";
          destination = "/installer.json";
          text = builtins.toJSON {
            layers = lib.drop (builtins.length env.parts.layers) combined.parts.layers;
            inputs = removeAttrs combined.parts.inputs (builtins.attrNames env.parts.inputs);
            install = combined.install or null;
          };
        };
      config = (pkgs.formats.yaml { }).generate "${name}-config.yaml" {
        environments = map (env: {
          inherit (env) name fingerprint;
          install = env.install or null;
        }) environments;
        installers = map (
          installer:
          removeAttrs installer [ "features" ]
          // {
            has_features = installer.features or [ ] != [ ];
          }
        ) installers;
        inherit testsuites;
      };

      # Resolve an environment manifest or installer additions on demand.
      resolveEnvironment = pkgs.writeShellApplication {
        name = "${name}-resolve-environment";
        runtimeInputs = [ pkgs.git ];
        text = ''
          root=$(git rev-parse --show-toplevel)
          # nix comes from PATH: the wrappers run under `nix run`.
          exec nix build --out-link "$TMACHINE_ENVIRONMENT_OUT_LINK" --print-out-paths "$root#${envsAttr}.$1"
        '';
      };

      env = {
        ANSIBLE_CONFIG = "${ansible}/ansible.cfg";
        TMACHINE_CONFIG = "${config}";
        TMACHINE_RESOLVE_ENVIRONMENT = "${resolveEnvironment}/bin/${name}-resolve-environment";
        TMACHINE_ASSEMBLE = "${assemble.launch}/bin/tmachine-assemble";
      };
      # Inputs default to the checkout's artifacts directory.
      setArtifacts = ''
        : "''${TMACHINE_ARTIFACTS:=$(git rev-parse --show-toplevel)/artifacts}"
        export TMACHINE_ARTIFACTS
      '';
      vmTools = [
        qemu
        pkgs.ansible
        pkgs.git
        pkgs.sshpass
      ];

      # `runtimeInputs` and `runtimeEnv` add to the runner, e.g. toolchains
      # for building test bundles.
      mkTestRunner =
        {
          runtimeInputs ? [ ],
          runtimeEnv ? { },
        }:
        pkgs.writeShellApplication {
          name = "openshell-test-runner";
          runtimeInputs =
            vmTools
            ++ [
              pkgs.cargo-nextest
              pkgs.coreutils
            ]
            ++ runtimeInputs;
          runtimeEnv = env // runtimeEnv;
          text = setArtifacts + ''
            exec ${testRunnerUnwrapped}/bin/openshell-test-runner "$@"
          '';
        };
    in
    {
      inherit config mkTestRunner;
      tmachine = pkgs.writeShellApplication {
        inherit name;
        runtimeInputs = vmTools;
        runtimeEnv = env;
        text = setArtifacts + ''
          exec ${tmachine}/bin/tmachine --config ${config} "$@"
        '';
      };
      # Without toolchains: for runs given `--bundle` or `--program`.
      testRunner = mkTestRunner { };
      environments = byName environments (
        env:
        env.disk
        // {
          installers = byName installers (additions env);
        }
      );
    };
}
