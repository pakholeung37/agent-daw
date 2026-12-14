"""Workspace entry point. Run from the repository root with uv run --locked."""
import argparse
import json
import os
import subprocess
import sys
from pathlib import Path


def run(*args):
    subprocess.run(args, check=True)


def check_domains():
    data = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"]
    ))
    domains = json.loads(Path("tools/workspace/package-domains.json").read_text())
    packages = sorted(pkg["name"] for pkg in data["packages"])
    if sorted(domains["sdk"] + domains["viewer"]) != packages:
        raise SystemExit("Every Cargo package must appear in exactly one test domain")
    for package in data["packages"]:
        if package["name"] in domains["sdk"]:
            for dep in package["dependencies"]:
                if dep["name"] in domains["viewer"] or dep["name"] == "gpui-kit":
                    raise SystemExit(f"GUI dependency in {package['name']}")
    return domains


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["check", "test", "demo", "review", "plugins"])
    parser.add_argument("--fixture", action="store_true")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--sf2")
    source.add_argument("--sfz")
    source.add_argument("--exs")
    source.add_argument("--au", action="store_true")
    parser.add_argument("--domain", choices=["sdk", "viewer"])
    args = parser.parse_args()
    domains = check_domains()
    if args.action == "plugins":
        build = "target/native" if args.fixture else "target/headless"
        run("cmake", "-S", "native/plugin-host", "-B", build, "-G", "Ninja",
            "-DCMAKE_BUILD_TYPE=Release", "-DDAW_TEST_PLUGIN=" + ("ON" if args.fixture else "OFF"))
        run("cmake", "--build", build, "--parallel", "4")
        run("cmake", "--install", build, "--component", "worker", "--prefix", str(Path("target/debug").resolve()))
        run("cargo", "build", "--locked", "-p", "daw-runtime")
    elif args.action == "check":
        run("cargo", "fmt", "--all", "--check")
        run("cargo", "clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings")
    elif args.action == "test":
        packages = ["--workspace"] if not args.domain else [
            flag for pkg in domains[args.domain] for flag in ("-p", pkg)]
        run("cargo", "test", "--locked", *packages)
        if args.fixture:
            paths = [Path(f"target/native/HostTest{name}_artefacts/Release/VST3").resolve()
                     for name in ("Gain", "Synth")]
            if not all(path.is_dir() for path in paths):
                raise SystemExit("run tools/dev.py plugins --fixture first")
            os.environ["DAW_TEST_PLUGINS"] = "1"
            os.environ["DAW_VST3_PATH"] = ";".join(map(str, paths))
        if args.domain != "viewer":
            run("cargo", "build", "--locked", "-p", "daw-runtime")
            run(sys.executable, "-m", "unittest", "discover", "-s", "crates/daw-python/tests", "-v")
    else:
        run("cargo", "build", "--locked", "-p", "daw-runtime")
        flags = ["--sf2", args.sf2] if args.sf2 else (["--au"] if args.au else [])
        if args.exs:
            run(sys.executable, "examples/exs.py", args.exs)
        elif args.sfz:
            run(sys.executable, "examples/sfz.py", args.sfz)
        else:
            run(sys.executable, "examples/session.py", *flags)
        if args.action == "review":
            command = ([sys.executable, "tools/review_macos.py"] if sys.platform == "darwin"
                       else ["cargo", "run", "--locked", "-p", "daw-viewer", "--"])
            root = Path("target/demo-au" if args.au else "target/demo")
            if args.exs:
                root = Path("target/demo-exs")
            elif args.sfz:
                root = Path("target/demo-sfz")
            run(*command, root / "session.daw.json", *([root / "mix.wav"] if flags or args.sfz or args.exs else []))


if __name__ == "__main__":
    main()
