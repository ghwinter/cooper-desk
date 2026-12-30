#requires -Version 7.2
# The release cache belongs to this project. Never purge CARGO_HOME or a shared target.
param(
    [switch]$Test,
    [switch]$WindowTest,
    [switch]$Offline,
    [ValidateRange(0, 1048576)][int]$MaxCacheMiB = 2560
)
$ErrorActionPreference = 'Stop'
$cache = Join-Path $PSScriptRoot 'target'
$release = Join-Path $cache 'release'
$entry = Join-Path $PSScriptRoot 'cooper-desk.exe'
$console = Join-Path $PSScriptRoot 'cooper-desk-cli.exe'
$stamp = Join-Path $cache 'release.inputs'
$common = @('--release', '--locked', '--target-dir', $cache, '--config', 'build.build-dir="target"')
if ($Offline) { $common += '--offline' }

function Clear-ProjectRelease {
    $expected = Join-Path (Resolve-Path -LiteralPath $PSScriptRoot).ProviderPath 'target\release'
    if ((Resolve-Path -LiteralPath $release).ProviderPath -ne $expected -or
        (Get-Item -LiteralPath $release).LinkType -or
        (Get-ChildItem -LiteralPath $release -Recurse -Force -Attributes ReparsePoint | Select-Object -First 1)) {
        throw '无法安全确认本项目的 Release 缓存目录。'
    }
    cargo clean @common
    if ($LASTEXITCODE -ne 0) { throw 'Release 缓存清理失败。' }
}

$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$previousNativeFlags = $env:AWS_LC_SYS_CFLAGS
Push-Location -LiteralPath $PSScriptRoot
try {
    # Avoid embedding the build machine's directory names in Rust diagnostics.
    $flags = @('-C', 'link-arg=/DEBUG:NONE', "--remap-path-prefix=$PSScriptRoot=.")
    # A per-process temporary directory would invalidate every cached crate.
    foreach ($root in @($HOME, $env:CARGO_HOME, $env:RUSTUP_HOME)) {
        if ($root) { $flags += "--remap-path-prefix=$root=/build" }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    # Native __FILE__ diagnostics are outside rustc's path remapping.
    # Limit the MSVC flags to this dependency. Preserve custom C toolchains.
    if (!$previousNativeFlags -and !$env:CC -and !$env:AWS_LC_SYS_CC -and !$env:CFLAGS) {
        $roots = @($HOME, $env:CARGO_HOME) | Where-Object { $_ -and $_ -notmatch '[\s,=]' }
        if ($roots) {
            $maps = $roots | ForEach-Object { "/pathmap:$_=." }
            $env:AWS_LC_SYS_CFLAGS = "/experimental:deterministic $($maps -join ' ')"
        }
    }
    # Cargo must create target itself so it can install CACHEDIR.TAG.
    if ((Test-Path -LiteralPath $cache) -and (Get-Item -LiteralPath $cache).LinkType) {
        throw 'target 必须是本项目的本地目录。'
    }
    $lock = [IO.FileStream]::new((Join-Path $PSScriptRoot '.build.lock'),
        'OpenOrCreate', 'ReadWrite', 'None', 4096, [IO.FileOptions]::DeleteOnClose)
    $inputs = @(
        (cargo --version)
        (rustc -vV)
        (Get-FileHash -LiteralPath 'Cargo.toml','Cargo.lock','.cargo/config.toml').Hash
    ) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw '缺少 Rust 工具链。' }
    if ((Test-Path -LiteralPath $release) -and (Test-Path -LiteralPath $stamp) -and
        [IO.File]::ReadAllText($stamp) -cne $inputs) {
        Write-Host '工具链或依赖、构建配置已变化，清理上一版 Release 缓存。'
        Clear-ProjectRelease
        [IO.File]::WriteAllText($stamp, $inputs)
    }
    if ($Test) {
        cargo test @common -j 8 --quiet
        if ($LASTEXITCODE -ne 0) { throw '测试失败，未发布。' }
    }
    if ($WindowTest) {
        cargo test @common --bin cooper-desk -j 8 --quiet window_tests::native_login_switch_and_draft_isolation -- --exact --ignored --test-threads=1
        if ($LASTEXITCODE -ne 0) { throw '原生窗口测试失败，未发布。' }
    }
    cargo build @common -j 8 --quiet
    if ($LASTEXITCODE -ne 0) { throw '编译失败，未发布。' }
    [IO.File]::WriteAllText($stamp, $inputs)
    if (Get-ChildItem -LiteralPath $release -File -Filter 'cooper_desk*.pdb') {
        throw '仍有应用调试文件，请检查 MSVC 链接参数。'
    }
    foreach ($dest in @($entry,$console)) {
        $artifact = Join-Path $release (Split-Path -Leaf $dest)
        $image = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($artifact))
        foreach ($root in @($PSScriptRoot, $HOME, $env:CARGO_HOME, $env:RUSTUP_HOME)) {
            if ($root -and ($image.Contains($root, [StringComparison]::OrdinalIgnoreCase) -or
                    $image.Contains($root.Replace('\', '/'), [StringComparison]::OrdinalIgnoreCase))) {
                Write-Warning '程序中仍有本机编译路径，仅供本地使用。请勿对外分发此文件。'
                break
            }
        }
        # Publish each executable through a second NTFS name, even after a cache clean.
        if (!(Test-Path -LiteralPath $dest) -or
            (Get-FileHash -LiteralPath $dest).Hash -ne (Get-FileHash -LiteralPath $artifact).Hash) {
            $staged = Join-Path $cache ([IO.Path]::GetRandomFileName())
            New-Item -ItemType HardLink -Path $staged -Target $artifact | Out-Null
            try { [IO.File]::Move($staged, $dest, $true) }
            finally { [IO.File]::Delete($staged) }
        }
    }
    $bytes = (Get-ChildItem -LiteralPath $release -Recurse -File -Force | Measure-Object Length -Sum).Sum
    if ($bytes -gt $MaxCacheMiB * 1MB) {
        Write-Host "超出 $MaxCacheMiB MiB 的构建后预算，保留程序，清除可再生的 Release 缓存。"
        Clear-ProjectRelease
        $bytes = 0
    }
    [pscustomobject]@{
        Application = $entry
        Console = $console
        ConsoleMiB = [math]::Round((Get-Item -LiteralPath $console).Length / 1MB, 2)
        ExecutableMiB = [math]::Round((Get-Item -LiteralPath $entry).Length / 1MB, 2)
        ReleaseMiB = [math]::Round($bytes / 1MB, 2)
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    $env:AWS_LC_SYS_CFLAGS = $previousNativeFlags
    if ($lock) { $lock.Dispose() }
    Pop-Location
}
