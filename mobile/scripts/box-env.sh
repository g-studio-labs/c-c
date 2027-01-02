# Sourced inside the build box. /opt/rustup is read-only, so its RUSTUP_HOME is
# overridden, not defaulted.
export RUSTUP_HOME="${CAC_RUSTUP_HOME:-/work/rustup-714}" RUSTUP_TOOLCHAIN=1.100.0
NDK_HOME="${CAC_NDK_HOME:-/work/android-ndk-r28c}"
MIN_SDK=26
