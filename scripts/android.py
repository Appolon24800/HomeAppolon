#!/usr/bin/env python3
"""Checks, builds, installs or runs the Android app.

  scripts/android.py check
  scripts/android.py build --release            signed when a key is there, else unsigned
  scripts/android.py install --serial emulator-5554
  scripts/android.py run --serial emulator-5554

Without --release a build is optimized Rust in a test app, dev.appolon.homelab.dev, that lives
beside the real one. ANDROID_HOME and ANDROID_NDK_HOME override the usual folders. On this
machine the native code is built under the lock that all projects share.
"""

import argparse
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ANDROID = ROOT / "android"
APP = ANDROID / "app"
LOCK = Path.home() / ".cache/sonora-perf/build.lock"
LIBRARY = "libhomelab.so"
ACTIVITY = "dev.appolon.homelab.MainActivity"
TARGETS = {
    "aarch64-linux-android": "arm64-v8a",
    "x86_64-linux-android": "x86_64",
}


def sdk() -> Path:
    for name in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if os.environ.get(name):
            return Path(os.environ[name])
    return Path.home() / "Android/Sdk"


def properties() -> dict[str, str]:
    lines = (ANDROID / "gradle.properties").read_text().splitlines()
    return dict(line.split("=", 1) for line in lines if line.startswith("homelab"))


def toolchain() -> Path:
    """The NDK's compilers and sysroot."""
    ndk = Path(os.environ.get("ANDROID_NDK_HOME") or sdk() / "ndk" / properties()["homelabNdkVersion"])
    host = {"Linux": "linux-x86_64", "Darwin": "darwin-x86_64"}.get(platform.system(), "")
    path = ndk / "toolchains/llvm/prebuilt" / host
    if not host or not path.is_dir():
        sys.exit(f"no NDK at {ndk}. Install it or set ANDROID_NDK_HOME.")
    return path


def environment(targets: list[str]) -> dict[str, str]:
    env = dict(os.environ)
    cargo = Path.home() / ".cargo/bin"
    tools = toolchain()
    java = Path("/usr/lib/jvm/java-21-openjdk")
    if "JAVA_HOME" not in env and java.is_dir():
        env["JAVA_HOME"] = str(java)
    env.update(
        ANDROID_HOME=str(sdk()),
        ANDROID_NDK_HOME=str(tools.parents[3]),
        PATH=f"{cargo}{os.pathsep}{env['PATH']}",
        RUSTC_WRAPPER="",
        # Lines in a crash report. They go to a file of their own, not into the APK.
        CARGO_PROFILE_RELEASE_DEBUG="line-tables-only",
        CARGO_PROFILE_RELEASE_STRIP="none",
    )
    for target in targets:
        lower = target.replace("-", "_")
        clang = tools / "bin" / f"{target}{properties()['homelabMinSdk']}-clang"
        env[f"CC_{lower}"] = str(clang)
        env[f"CXX_{lower}"] = f"{clang}++"
        env[f"AR_{lower}"] = str(tools / "bin/llvm-ar")
        env[f"CARGO_TARGET_{lower.upper()}_LINKER"] = str(clang)
        # Pages of 16 KB, a build ID that ties a crash report to its symbols, one copy of
        # functions that are the same, and the short form of the relocations (Android 9).
        linker = [
            "-z,max-page-size=16384", "--build-id=sha1", "--icf=safe",
            "--pack-dyn-relocs=android+relr", "--use-android-relr-tags",
        ]
        env[f"CARGO_TARGET_{lower.upper()}_RUSTFLAGS"] = " ".join(
            f"-C link-arg=-Wl,{flag}" for flag in linker
        )
    return env


def take_lock() -> None:
    """Starts this script again under the lock, so one build holds it from start to end."""
    if LOCK.exists() and shutil.which("flock") and not os.environ.get("HOMELAB_LOCKED"):
        os.environ["HOMELAB_LOCKED"] = "1"
        command = ["flock", str(LOCK), "nice", "-n", "10", sys.executable, *sys.argv]
        os.execvp(command[0], command)


def start(command: list, env: dict[str, str] | None = None, cwd: Path = ROOT) -> subprocess.Popen:
    command = [str(part) for part in command]
    print("+", " ".join(command), flush=True)
    return subprocess.Popen(command, env=env, cwd=cwd)


def run(command: list, env: dict[str, str] | None = None, cwd: Path = ROOT) -> None:
    code = start(command, env, cwd).wait()
    if code:
        sys.exit(code)


def targets(args: argparse.Namespace) -> list[str]:
    return [args.target] if args.target else list(TARGETS)


def check(args: argparse.Namespace) -> None:
    take_lock()
    env = environment(targets(args))
    for target in targets(args):
        run(
            ["cargo", "clippy", "--locked", "-p", "homelab", "-p", "android_host", "--lib",
             "--target", target, "--", "-D", "warnings"],
            env,
        )


def native(variant: str, chosen: list[str], env: dict[str, str]) -> None:
    """Builds the library, and splits it into what the APK carries and its symbols."""
    folder = APP / "build/rust" / variant
    symbols = APP / "build/symbols" / variant
    for old in (folder, symbols):
        shutil.rmtree(old, ignore_errors=True)
    output = Path(env.get("CARGO_TARGET_DIR") or ROOT / "target")
    tools = toolchain() / "bin"
    build = ["cargo", "build", "--locked", "--release", "-p", "homelab", "--lib"]
    run(build + [flag for target in chosen for flag in ("--target", target)], env)
    for target in chosen:
        built = ROOT / output / target / "release" / LIBRARY
        packed = folder / TARGETS[target] / LIBRARY
        kept = symbols / TARGETS[target] / f"{LIBRARY}.dbg"
        packed.parent.mkdir(parents=True)
        kept.parent.mkdir(parents=True)
        run([tools / "llvm-objcopy", "--only-keep-debug", "--compress-debug-sections=zlib", built, kept])
        run([tools / "llvm-objcopy", "--strip-all", built, packed])
        needed = subprocess.run(
            [tools / "llvm-readelf", "-d", packed], capture_output=True, text=True, check=True,
        ).stdout
        if "libc++_shared.so" in needed:
            shutil.copy2(tools.parent / "sysroot/usr/lib" / target / "libc++_shared.so", packed.parent)


def apk(variant: str) -> Path:
    folder = APP / "build/outputs/apk" / variant
    found = sorted(folder.glob("*.apk"))
    if len(found) != 1:
        sys.exit(f"expected one APK in {folder}, found {len(found)}")
    return found[0]


def build(args: argparse.Namespace) -> Path:
    take_lock()
    chosen = targets(args)
    env = environment(chosen)
    variant = "release" if args.release else "staging"
    shutil.rmtree(APP / "build/outputs/apk" / variant, ignore_errors=True)
    gradle = [
        ANDROID / "gradlew", "--console=plain",
        f"-PhomelabAbis={','.join(TARGETS[target] for target in chosen)}",
    ]
    if args.version_code:
        gradle.append(f"-PappVersionCode={args.version_code}")
    if args.version_name:
        gradle.append(f"-PappVersionName={args.version_name}")
    # Kotlin compiles beside Rust, and packaging then finds it done.
    name = variant.capitalize()
    kotlin = start([*gradle, f":app:compile{name}Kotlin"], env, ANDROID)
    try:
        native(variant, chosen, env)
    finally:
        failed = kotlin.wait()
    if failed:
        sys.exit(failed)
    run([*gradle, f":app:assemble{name}"], env, ANDROID)
    path = apk(variant)
    print(f"{path} {path.stat().st_size / 1e6:.1f} MB")
    return path


def adb(args: argparse.Namespace) -> list[str]:
    # More than one phone is usually connected, and some belong to other work.
    if not args.serial:
        sys.exit("name the device with --serial")
    return [shutil.which("adb") or str(sdk() / "platform-tools/adb"), "-s", args.serial]


def install(args: argparse.Namespace) -> None:
    device = adb(args)
    path = apk("release" if args.release else "staging") if args.no_build else build(args)
    run([*device, "install", "-r", path])


def launch(args: argparse.Namespace) -> None:
    install(args)
    package = "dev.appolon.homelab" + ("" if args.release else ".dev")
    run([*adb(args), "shell", "am", "start", "-n", f"{package}/{ACTIVITY}"])


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, action, about in (
        ("check", check, "lint the Rust code for Android"),
        ("build", build, "build the library and the APK"),
        ("install", install, "build and install the APK"),
        ("run", launch, "build, install and start the app"),
    ):
        command = commands.add_parser(name, help=about)
        command.set_defaults(run=action)
        command.add_argument("--target", choices=TARGETS, help="only this one, for a faster build")
        if name == "check":
            continue
        command.add_argument("--release", action="store_true", help="the real application ID")
        command.add_argument("--version-code", type=int)
        command.add_argument("--version-name")
        if name != "build":
            command.add_argument("--serial")
            command.add_argument("--no-build", action="store_true", help="use the last APK")
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
