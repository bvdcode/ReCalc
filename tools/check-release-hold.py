#!/usr/bin/env python3
"""Check that only the browser package ships from main.

The desktop and image releases require component-specific tags or an
explicit manual run with a dry run as the default.
"""

import pathlib
import re
import sys

import yaml

RELEASES = sorted(pathlib.Path(".github/workflows").glob("release-*.yml"))


def main() -> int:
    if not RELEASES:
        print("no release workflows found", file=sys.stderr)
        return 1

    problems = []
    for path in RELEASES:
        spec = yaml.safe_load(path.read_text())
        # PyYAML reads the `on:` key as the boolean True.
        triggers = spec.get("on", spec.get(True)) or {}

        if path.name == "release-sdk.yml":
            if triggers != {"push": {"branches": ["main"]}}:
                problems.append(f"{path.name}: release only on pushes to main")
            jobs = spec.get("jobs", {})
            for step in jobs.get("package", {}).get("steps", []):
                action = step.get("uses", "")
                if action and not action.startswith("./") and not re.search(r"@[0-9a-f]{40}$", action):
                    problems.append(f"{path.name}: pin {action} to a commit")
            release = jobs.get("release", {})
            workflow = r"bvdcode/github-workflows/\.github/workflows/release\.yml@[0-9a-f]{40}"
            if not re.fullmatch(workflow, release.get("uses", "")):
                problems.append(f"{path.name}: pin the GitHub Release workflow to a commit")
            if release.get("needs") != "package" or not release.get("with", {}).get("artifact-name"):
                problems.append(f"{path.name}: publish the tested package as a release asset")
            if spec.get("concurrency", {}).get("queue") != "max":
                problems.append(f"{path.name}: queue pushes while the previous release is running")
            continue

        push = triggers.get("push") or {}
        if "branches" in push:
            problems.append(
                f"{path.name}: publishes on a push to {push['branches']} — "
                f"merging would release"
            )
        tags = push.get("tags") or []
        if not tags and "workflow_dispatch" not in triggers:
            problems.append(f"{path.name}: has no tag trigger and no manual trigger")
        for pattern in tags:
            # `v*` would be claimed by every component at once.
            if not pattern.split("-")[0].split("_")[0].isalpha() or pattern.startswith("v"):
                problems.append(
                    f"{path.name}: tag pattern {pattern!r} is not component-scoped; "
                    f"two workflows watching it means one tag fires both"
                )

        dispatch = triggers.get("workflow_dispatch")
        if isinstance(dispatch, dict):
            dry = (dispatch.get("inputs") or {}).get("dry_run")
            if dry is None:
                problems.append(
                    f"{path.name}: can be run by hand with no dry_run input, so the "
                    f"safe path is the one nobody chose"
                )
            elif dry.get("default") is not True:
                problems.append(
                    f"{path.name}: dry_run defaults to {dry.get('default')!r}; a "
                    f"manual run must not publish unless somebody says so"
                )

    # Every image a release publishes has a registry page in the repository.
    #
    # The alternative is pasting one into a web form on release day, where it is
    # never reviewed and goes stale the moment anything changes. A public image
    # with no description is also the one thing a prospective user sees first.
    for path in RELEASES:
        spec_text = path.read_text()
        for image in re.findall(r"- image: ([a-z0-9-]+)", spec_text):
            page = pathlib.Path(f"docs/registry/{image}.md")
            if not page.exists():
                problems.append(
                    f"{path.name}: publishes the image {image!r} and {page} does not "
                    f"exist, so it would land with no description"
                )

    if problems:
        print("release workflows that could publish by accident:", file=sys.stderr)
        for problem in problems:
            print(f"  {problem}", file=sys.stderr)
        return 1

    print(f"release hold: {len(RELEASES)} workflows checked for component-specific triggers")
    return 0


if __name__ == "__main__":
    sys.exit(main())
