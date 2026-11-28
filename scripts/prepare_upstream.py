"""Apply the pinned integration, or probe a new PhotoCraft release in isolation."""
from __future__ import annotations
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit
from urllib.request import Request, urlopen


def git(repo: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["git", "-c", f"safe.directory={repo.as_posix()}", "-C", str(repo), *args],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
        env={**os.environ, "GIT_LFS_SKIP_SMUDGE": "1"},
    )


def patch_paths(root, patch):
    paths = git(root, "apply", "--numstat", str(patch))
    if paths.returncode:
        raise RuntimeError(paths.stderr.strip())
    return [line.split("\t", 2)[2] for line in paths.stdout.splitlines()]


def probe(repo, commit, config, patch, paths, tag=None):
    results = {}
    for path in paths:
        args = (f"--include={path}", str(patch))
        check = git(repo, "apply", "--check", *args)
        if not check.returncode:
            results[path] = {"status": "can_apply"}
        elif not git(repo, "apply", "--reverse", "--check", *args).returncode:
            results[path] = {"status": "already_applied"}
        else:
            results[path] = {"status": "conflict", "message": check.stderr.strip()}
    states = {item["status"] for item in results.values()}
    clean = states in ({"can_apply"}, {"already_applied"})
    print(json.dumps({
        "checkout": str(repo), "upstream_tag": tag, "upstream_commit": commit,
        "pinned_commit": config["commit"], "matching_pin": commit == config["commit"],
        "source_hooks_clean": all(item["status"] != "conflict" for path, item in results.items()
                                  if path != "Cargo.lock"),
        "raw_patch_clean": clean, "build_tested": False, "files": results,
    }, indent=2))
    return 0 if clean else 2


def fetch_release(root, config, tag, paths):
    repository = config["repository"]
    if tag == "latest":
        request = Request("https://github.com/storytold/photocraft/releases/latest",
                          headers={"User-Agent": "PhotoCraft-Natural-Shaping-release-check"})
        with urlopen(request, timeout=20) as stream:
            release = urlsplit(stream.geturl())
        match = re.fullmatch(r"/storytold/photocraft/releases/tag/([^/]+)", release.path)
        if release.netloc != "github.com" or not match:
            raise ValueError("The official latest release did not resolve to a tag. Pass an explicit release tag.")
        tag = match.group(1)
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-rc\.[0-9]+)?", tag):
        raise ValueError("Choose a published tag such as v0.23.1.")
    parent = root / "test-output" / "upstream-release-checks"
    parent.mkdir(parents=True, exist_ok=True)
    checkout = parent / tag
    if checkout.exists():
        origin = git(checkout, "remote", "get-url", "origin")
        head = git(checkout, "rev-parse", "HEAD")
        state = git(checkout, "status", "--porcelain")
        if not (checkout / ".git").is_dir() or any(p.returncode for p in (origin, head, state)) or state.stdout:
            raise ValueError(f"Choose a clean release checkout. Existing checkout: {checkout}")
        remote = git(checkout, "ls-remote", "--tags", repository, f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}")
        refs = dict(line.split()[::-1] for line in remote.stdout.splitlines())
        expected = refs.get(f"refs/tags/{tag}^{{}}", refs.get(f"refs/tags/{tag}"))
        if remote.returncode or origin.stdout.strip() != repository or head.stdout.strip() != expected:
            raise ValueError(f"Could not match the existing checkout to the official tag {tag}: {checkout}")
        return checkout, tag
    with TemporaryDirectory(prefix=".fetch-", dir=parent) as directory:
        candidate = Path(directory) / "source"
        for repo, args in (
            (parent, ("clone", "--single-branch", "--branch", tag, "--depth", "1", "--filter=blob:none",
                      "--no-checkout", "--no-tags", repository, str(candidate))),
            (candidate, ("sparse-checkout", "set", "--no-cone",
                         *(f"/{path}" for path in sorted(set(paths) | {"Cargo.toml"})))),
            (candidate, ("checkout", "--detach", "HEAD")),
        ):
            result = git(repo, *args)
            if result.returncode:
                raise RuntimeError(result.stderr.strip())
        candidate.rename(checkout)
    return checkout, tag


def main() -> int:
    root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", type=Path, default=root / "vendor" / "photocraft")
    parser.add_argument("--config", type=Path, default=root / "integration" / "upstream.json",
                        help="Compatibility config for the desired pinned PhotoCraft host.")
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--apply", action="store_true", help="Apply the patch to the reviewed pinned version.")
    action.add_argument("--probe", action="store_true", help="Check source hooks and lockfile of an existing checkout.")
    action.add_argument("--check-release", nargs="?", const="latest", metavar="TAG",
                        help="Fetch a sparse checkout into test-output and probe it. Defaults to the latest stable tag.")
    args = parser.parse_args()
    repo = args.upstream.resolve()
    config = json.loads(args.config.read_text("utf-8"))
    patch = root / "integration" / config["integration_patch"]
    tag = None
    if args.probe or args.check_release:
        try:
            paths = patch_paths(root, patch)
            if args.check_release:
                repo, tag = fetch_release(root, config, args.check_release, paths)
        except (KeyError, OSError, RuntimeError, ValueError) as error:
            print(str(error), file=sys.stderr)
            return 2
    head = git(repo, "rev-parse", "HEAD")
    if head.returncode:
        print(head.stderr.strip(), file=sys.stderr)
        return 2
    commit = head.stdout.strip()
    if args.probe or args.check_release:
        return probe(repo, commit, config, patch, paths, tag)
    if commit != config["commit"]:
        print("Upstream revision changed. Review and regenerate the integration patch before applying.", file=sys.stderr)
        return 2
    check = git(repo, "apply", "--check", str(patch))
    if check.returncode:
        reverse = git(repo, "apply", "--reverse", "--check", str(patch))
        if reverse.returncode == 0:
            print("Integration already applied; independent module remains outside upstream.")
            return 0
        print(check.stderr.strip(), file=sys.stderr)
        return 2
    if args.apply:
        result = git(repo, "apply", str(patch))
        if result.returncode:
            print(result.stderr.strip(), file=sys.stderr)
            return 2
        print("Integration applied.")
    else:
        print("Pinned upstream and integration patch verified. Use --apply to install hooks.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
