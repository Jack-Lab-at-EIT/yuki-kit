# 只在一次性 Windows runner 中使用合成条目。两组共用下载，编译输出互不复用。
#Requires -Version 7.4
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:COST_RUNNER -ne 'github-hosted') {
    throw 'Use a disposable GitHub-hosted Windows runner'
}

$env:CARGO_INCREMENTAL = '0'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTC_WRAPPER = ''
$env:RUSTC_WORKSPACE_WRAPPER = ''
$work = Join-Path $env:RUNNER_TEMP ("costs-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$old = New-Item -ItemType Directory -Path (Join-Path $work 'baseline') -Force
Copy-Item -Path @('crates', 'Cargo.toml', 'rust-toolchain.toml', '.cargo') -Destination $old.FullName -Recurse
git show 88bec0618af5822dc8371555a9b2547df57b966b:Cargo.lock |
    Set-Content -Encoding utf8NoBOM -LiteralPath (Join-Path $old.FullName 'Cargo.lock')
$manifest = Join-Path $old.FullName 'crates/yuki-platform/Cargo.toml'
(Get-Content -LiteralPath $manifest) -replace '^(windows-native-keyring-store = .*)default-features = false, ', '$1' |
    Set-Content -Encoding utf8NoBOM -LiteralPath $manifest

$roots = @{ baseline = $old.FullName; candidate = $PWD.Path }
$measurements = @{ baseline = @(); candidate = @() }
$probes = @{}
$target = 'x86_64-pc-windows-msvc'
rustc -Vv
foreach ($name in 'baseline', 'candidate') {
    Push-Location $roots[$name]
    try {
        cargo fetch --locked --target $target
        $plain = cargo tree --frozen -p yuki-platform --target $target -e normal,build --prefix none
        if ($plain -match 'keyring') { throw 'Default features pulled in a credential backend' }
        $graph = cargo tree --frozen -p yuki-platform --target $target -e normal,build --features credentials --prefix none --no-dedupe
        $packages = @($graph | Select-Object -Skip 1 | Sort-Object -Unique)
        $packages | Write-Host
        $hasRegex = [bool]($packages -match '^regex v')
        if ($hasRegex -ne ($name -eq 'baseline')) { throw "Unexpected regex dependency for $name" }
        Write-Host "RESULT $name dependencies=$($packages.Count) regex=$hasRegex"
    } finally {
        Pop-Location
    }
}

foreach ($round in 1..3) {
    $order = if ($round % 2) { 'baseline', 'candidate' } else { 'candidate', 'baseline' }
    foreach ($name in $order) {
        Push-Location $roots[$name]
        try {
            $dir = Join-Path $work "$name-$round"
            $timer = [System.Diagnostics.Stopwatch]::StartNew()
            cargo build --frozen --release --target $target --target-dir $dir -p yuki-platform --features credentials --example credential_probe
            $timer.Stop()
            $probes[$name] = Join-Path $dir "$target/release/examples/credential_probe.exe"
            $bytes = (Get-Item -LiteralPath $probes[$name]).Length
            $measurements[$name] += $timer.ElapsedMilliseconds
            Write-Host "RESULT $name round=$round cold_ms=$($timer.ElapsedMilliseconds) stripped_bytes=$bytes"
        } finally {
            Pop-Location
        }
    }
}

foreach ($name in 'baseline', 'candidate') {
    $median = ($measurements[$name] | Sort-Object)[1]
    Write-Host "RESULT $name median_ms=$median"
    $probe = $probes[$name]
    & $probe cycle
    & $probe invalid
}

# 双向互读和交叉删除能识别目标名漂移或暗中生成第二个条目。
$before = $probes.baseline
$after = $probes.candidate
$account = "runner-测试-$([guid]::NewGuid())"
& $before missing $account
& $after missing $account
& $before write $account '初始值-α'
try {
    & $after read $account '初始值-α'
    & $after write $account '替换值-β'
    & $before read $account '替换值-β'
    & $after delete $account
    & $before missing $account
    & $after write $account '新建值-γ'
    & $before read $account '新建值-γ'
    & $before delete $account
    & $after missing $account
} catch {
    # 若两个版本写到了不同目标，错误路径也分别清理本次随机测试账号。
    foreach ($probe in $before, $after) {
        try { & $probe delete $account } catch { Write-Warning 'Test entry absent or unavailable' }
    }
    throw
}
Write-Host 'RESULT Windows cross-read, replace, delete, Unicode, invalid identifiers: passed'
