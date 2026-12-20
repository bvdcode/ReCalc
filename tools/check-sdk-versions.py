#!/usr/bin/env python3
"""Check SDK source versions and exact internal dependency pins."""

from __future__ import annotations

import json
import pathlib
import sys

PACKAGES = ("engine", "react", "sheet")


def main() -> int:
    root = pathlib.Path(__file__).resolve().parent.parent
    seen: dict[str, str] = {}
    manifests: dict[str, dict] = {}
    for name in PACKAGES:
        path = root / "sdk" / "packages" / name / "package.json"
        try:
            data = json.loads(path.read_text())
        except (OSError, ValueError) as why:
            print(f"::error::could not read {path}: {why}")
            return 1
        manifests[name] = data
        seen[data.get("name", name)] = data.get("version", "")

    versions = set(seen.values())
    if len(versions) != 1:
        print("the SDK packages do not agree on a version:")
        for pkg, version in sorted(seen.items()):
            print(f"  {pkg}: {version}")
        return 1
    version = versions.pop()

    # The pin between them, which is the one that fails silently.
    bad = []
    for name, data in manifests.items():
        for field in ("dependencies", "peerDependencies"):
            for dep, want in (data.get(field) or {}).items():
                if dep.startswith("@opencalc/") and want != version:
                    bad.append(f"{data['name']} {field}.{dep} = {want}, not {version}")
    if bad:
        print("an SDK package pins a sibling at a different version:")
        for line in bad:
            print(f"  {line}")
        print()
        print("npm resolves this rather than refusing it, so nothing fails and a")
        print("consumer installs two copies of one package at two versions.")
        return 1

    print(f"sdk versions: {len(PACKAGES)} packages agree on {version}, sibling pins match")
    return 0


if __name__ == "__main__":
    sys.exit(main())
