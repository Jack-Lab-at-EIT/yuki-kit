#!/usr/bin/env bash
# 在 Ubuntu 24.04 runner 的同一依赖缓存上交错冷编译。仅运行隔离容器中的合成凭据。
set -euo pipefail
if [[ ${GITHUB_ACTIONS:-} != true || ${COST_RUNNER:-} != github-hosted ]]; then
    echo "Use a disposable GitHub-hosted Linux runner" >&2
    exit 1
fi
export LC_ALL=C CARGO_INCREMENTAL=0
unset RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER CARGO_BUILD_BUILD_DIR
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends libdbus-1-dev pkg-config binutils
rustc -Vv
git rev-parse HEAD
dpkg-query -W libdbus-1-dev pkg-config binutils
cargo fetch --locked --target x86_64-unknown-linux-gnu
options=(-p yuki-platform --features credentials)
mkdir "$work/bin"
for mode in vendored system; do
    mkdir "$work/$mode"
    cp -R crates Cargo.toml Cargo.lock rust-toolchain.toml "$work/$mode/"
done
cd "$work"
sed -i 's/"crypto-rust", "vendored"/"crypto-rust"/' system/crates/yuki-platform/Cargo.toml
# 移除 vendored 会改变 libdbus-sys 的 cc 边。只允许锁文件删除依赖，不允许换版本。
(
    cd system
    cargo tree --offline "${options[@]}" >/dev/null
)
for mode in vendored system; do
    (
        cd "$mode"
        cargo tree --frozen "${options[@]}" -e normal,build --prefix none --format '{p}' \
            | sed 's/ (\*)$//' | sort -u > graph
        cat graph
        echo "RESULT $mode normal_build_dependencies=$(( $(wc -l < graph) - 1 ))"
    )
done
python3 - <<'CHECK'
import tomllib
def packages(mode):
    with open(f"{mode}/Cargo.lock", "rb") as lock:
        return {tuple(p.get(k) for k in ("name", "version", "source", "checksum"))
                for p in tomllib.load(lock)["package"]}
if packages("system") - packages("vendored"):
    raise SystemExit("system build unexpectedly changed a dependency version")
CHECK

for round in 1 2 3; do
    for mode in vendored system; do
        out="$work/$mode-$round"
        start=$(date +%s%3N)
        (cd "$mode" && cargo build --quiet --frozen --release "${options[@]}" \
            --target-dir "$out" --example credential_probe)
        elapsed=$(( $(date +%s%3N) - start ))
        echo "$elapsed" >> "$mode.times"
        echo "RESULT $mode round=$round cold_ms=$elapsed"
        strip --strip-all -o "bin/$mode" "$out/release/examples/credential_probe"
    done
done
for mode in vendored system; do
    echo "RESULT $mode median_ms=$(sort -n "$mode.times" | sed -n 2p) stripped_bytes=$(stat -c %s "bin/$mode")"
    chmod 755 "bin/$mode"
    readelf -d "bin/$mode" | grep NEEDED
    linkage=vendored
    if readelf -d "bin/$mode" | grep 'NEEDED.*libdbus-1'; then
        linkage=system
    fi
    test "$linkage" = "$mode"
done

# 单独构造安装环境，不继承开发机的头文件、服务或用户目录。
image=$(docker build --quiet - <<'DOCKER'
FROM ubuntu:24.04
RUN apt-get update -qq && apt-get install -y --no-install-recommends libdbus-1-3 dbus-daemon gnome-keyring
USER ubuntu
ENV HOME=/home/ubuntu
DOCKER
)
docker run --rm -i -e GITHUB_ACTIONS=true -e COST_RUNNER=github-hosted --network none --mount "type=bind,src=$work/bin,dst=/probe,readonly" \
    "$image" bash -seu <<'RUNTIME'
dpkg-query -W libdbus-1-3 dbus-daemon gnome-keyring
test ! -e /usr/include/dbus-1.0/dbus/dbus.h
export XDG_RUNTIME_DIR
XDG_RUNTIME_DIR=$(mktemp -d)
for mode in vendored system; do
    ldd "/probe/$mode"
    DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/absent" "/probe/$mode" missing-service
    start=$(date +%s%3N)
    dbus-run-session -- bash -eu -c '
        printf "%s" ephemeral | gnome-keyring-daemon --unlock --components=secrets
        "$1" cycle
    ' probe "/probe/$mode"
    echo "RESULT $mode unavailable=ok cycle=ok session_cycle_ms=$(( $(date +%s%3N) - start ))"
done
RUNTIME
