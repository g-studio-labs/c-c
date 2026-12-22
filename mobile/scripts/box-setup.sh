#!/usr/bin/env bash
# Prepares the build box once: the Rust targets and a trimmed Linux NDK under
# /work. Runs inside the box: scripts/remote.sh -- mobile/scripts/box-setup.sh
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/box-env.sh"
NDK_ZIP=android-ndk-r28c-linux.zip
# From https://dl.google.com/android/repository/repository2-3.xml
NDK_SHA1=a7b54a5de87fecd125a17d54f73c446199e72a64

rustup target add aarch64-linux-android x86_64-linux-android

if [[ -x "$NDK_HOME/bin/clang" ]]; then
  echo "NDK already at $NDK_HOME"
  exit 0
fi

work="$(mktemp -d /work/tmp/ndk.XXXXXX)"
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/$NDK_ZIP" "https://dl.google.com/android/repository/$NDK_ZIP"
echo "$NDK_SHA1  $work/$NDK_ZIP" | sha1sum -c -

# The box has no unzip, and zipfile.extractall drops symlinks and modes. Only
# the compiler, the linker and the two 64-bit sysroots are kept.
python3 -I - "$work/$NDK_ZIP" "$work/ndk" <<'PY'
import os, re, stat, sys, zipfile

archive, target = sys.argv[1:]
prefix = "android-ndk-r28c/toolchains/llvm/prebuilt/linux-x86_64/"
keep = [
    r"bin/(clang|clang\+\+|clang-\d+|ld|ld\.lld|lld|llvm-(ar|ranlib|strip|objcopy|readelf|nm))$",
    r"lib/[^/]+\.so[^/]*$",
    r"lib/clang/\d+/include/",
    r"lib/clang/\d+/lib/linux/(aarch64|x86_64)/",
    r"lib/clang/\d+/lib/linux/libclang_rt\.builtins-(aarch64|x86_64)-android\.a$",
    r"sysroot/usr/include/",
    r"sysroot/usr/lib/(aarch64|x86_64)-linux-android/([^/]+|26/[^/]+)$",
]
rule = re.compile("|".join(f"(?:{r})" for r in keep))
root = os.path.realpath(target)
with zipfile.ZipFile(archive) as z:
    for info in z.infolist():
        if info.is_dir() or not info.filename.startswith(prefix):
            continue
        name = info.filename[len(prefix):]
        if not rule.match(name):
            continue
        path = os.path.normpath(os.path.join(root, name))
        assert path.startswith(root + os.sep), name
        os.makedirs(os.path.dirname(path), exist_ok=True)
        mode = info.external_attr >> 16
        if stat.S_ISLNK(mode):
            os.symlink(z.read(info).decode(), path)
            continue
        with z.open(info) as src, open(path, "wb") as dst:
            while chunk := src.read(1 << 20):
                dst.write(chunk)
        os.chmod(path, 0o755 if mode & 0o111 else 0o644)
PY
mv "$work/ndk" "$NDK_HOME"
du -sh "$NDK_HOME"
"$NDK_HOME/bin/clang" --version | head -1
