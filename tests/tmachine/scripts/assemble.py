# SPDX-License-Identifier: Apache-2.0
"""Pack immutable Nix outputs into temporary QEMU devices at launch."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def pack_inputs(inputs):
    # mkfs imports a directory. Never modify the source images in the store.
    with tempfile.TemporaryDirectory(dir=".") as staging:
        Path(staging).chmod(0o755)
        size = 0
        for name, source in sorted(inputs.items()):
            if any(part in ("", ".", "..") for part in name.split("/")):
                sys.exit(f"tmachine: invalid image destination: {name}")
            path = Path(staging, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, path)
            path.chmod(0o644)
            size += path.stat().st_size
        # ext4 inode creation times can vary even with E2FSPROGS_FAKE_TIME.
        # Identify the files the guest sees, in canonical path order.
        files = subprocess.check_output(
            ["sha256sum", "--zero", "--", *sorted(inputs)], cwd=staging
        )
        subprocess.run(
            [
                "mkfs.ext4",
                "-q",
                "-F",
                "-L",
                "TMACHINE_IN",
                "-U",
                "0d3a9f2e-7c41-4f0b-8b6e-2a5c9e1d4f70",
                "-E",
                "hash_seed=0d3a9f2e-7c41-4f0b-8b6e-2a5c9e1d4f70",
                "-d",
                staging,
                "inputs.ext4",
                f"{(size + 1048575) // 1048576 + 64}M",
            ],
            env={**os.environ, "E2FSPROGS_FAKE_TIME": "315532800"},
            check=True,
        )
        return subprocess.check_output(["sha256sum"], input=files).split()[0]


def main(finish, directory, fingerprint, installer=None):
    manifest = Path(directory, "environment.json").read_bytes()
    digest = subprocess.check_output(["sha256sum"], input=manifest).split()[0].decode()
    if digest != fingerprint:
        sys.exit("tmachine: prebuilt environment does not match configured boot inputs")
    env = json.loads(manifest)
    image = Path(env["image"])
    layers = env["layers"]
    inputs = env["inputs"]
    if installer:
        extra = json.loads(Path(installer, "installer.json").read_bytes())
        layers.extend(extra["layers"])
        if inputs.keys() & extra["inputs"].keys():
            sys.exit("tmachine: conflicting installer image paths")
        inputs.update(extra["inputs"])

    for name in ("rootfs.qcow2", "vmlinuz", "initrd", "root-args"):
        Path(name).symlink_to(image / name)
    subprocess.run(
        [
            "bsdtar",
            "--format=pax",
            "--options",
            "xattrheader=SCHILY",
            "-cf",
            "layers.tar",
            *("@" + path for path in layers),
        ],
        check=True,
    )
    subprocess.run([sys.executable, finish, image / "dirs"], check=True)
    shutil.copyfile(image / "identity", "identity")
    with Path("identity").open("ab") as identity:
        subprocess.run(["sha256sum", "layers.tar"], stdout=identity, check=True)
        if inputs:
            identity.write(pack_inputs(inputs) + b"  inputs\n")


if __name__ == "__main__":
    main(*sys.argv[1:])
