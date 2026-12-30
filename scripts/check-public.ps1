#requires -Version 7.0
# Inspect the entire index, including unchanged blobs and partially staged files.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$utf8 = [Text.UTF8Encoding]::new($false, $true)
$allowed = '\A(?:Cargo\.(?:toml|lock)|\.cargo/config\.toml|\.gitignore|\.gitattributes|README\.md|LICENSE|SECURITY\.md|AGENTS\.md|\.agents/skills/cooper-desk/(?:SKILL\.md|agents/openai\.yaml)|build\.ps1|build\.rs|assets/app\.svg|src/[\w-]+\.rs|src/bin/cooper-desk-cli\.rs|tests/cli\.rs|scripts/(?:check-public|sign-release)\.ps1|\.githooks/pre-commit|\.github/workflows/ci\.yml)\z'
$rules = [ordered]@{
    'binary data' = '[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]'
    'local path' = '(?<![\w+.-])[a-z]:[\\/]|/(?:home|Users|root)/|\\\\[\w.-]+\\[\w$.-]+'
    'email address' = '[\w.+%-]+@(?!(?:[\w-]+\.)*(?:example\.(?:com|net|org)|test|invalid|example|localhost)(?![\w-]|\.[\w-]))(?:[\w-]+\.)+[\p{L}]{2,}'
    'Cooper credential or identifier' = '\bcoop_(?:live|test|at|rt|key|api|pat)_[\w.-]+|\b(?:inb|msg)_[\w-]{20,}'
    'access token' = '\b(?:gh[pousr]_|github_pat_|glpat-|xox[baprs]-|sk[-_]|rk_live_|hf_|npm_|AIza|AKIA|ASIA)[\w-]{12,}|\bBearer\s+[\w.+/-]{12,}|\beyJ[\w-]+\.[\w-]+\.[\w-]+'
    'literal secret' = '\b(?:api[_-]?key|password|secret|access[_-]?token|client[_-]?secret)\b["'']?\s*[:=]\s*["'']?[\w.+/-]{16,}|-----BEGIN [A-Z ]*PRIVATE KEY-----'
}

function Read-GitText([string[]]$Arguments) {
    # Read bytes directly. PowerShell text pipelines can silently replace bad UTF-8.
    $info = [Diagnostics.ProcessStartInfo]::new('git')
    $info.WorkingDirectory = $root
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $info.RedirectStandardError = $true
    foreach ($arg in @('--no-lazy-fetch', '--no-replace-objects', "--git-dir=$root/.git") + $Arguments) {
        $info.ArgumentList.Add($arg)
    }
    $process = [Diagnostics.Process]::Start($info)
    $bytes = [IO.MemoryStream]::new()
    try {
        $process.BeginErrorReadLine()
        $process.StandardOutput.BaseStream.CopyTo($bytes)
        $process.WaitForExit()
        if ($process.ExitCode -ne 0) { throw 'Git read failed' }
        $utf8.GetString($bytes.ToArray())
    } finally {
        $process.Dispose()
        $bytes.Dispose()
    }
}

$entry = 0
try {
    $index = Read-GitText @('ls-files', '--stage', '--full-name', '-z')
    if (!$index) { throw 'Empty index' }
    foreach ($record in $index.Split([char]0, [StringSplitOptions]::RemoveEmptyEntries)) {
        $entry++
        if ($record -cnotmatch '\A100(?:644|755) ([0-9a-f]{40}|[0-9a-f]{64}) 0\t(.+)\z') {
            throw 'Invalid mode or stage'
        }
        $oid = $Matches[1]
        if ($Matches[2] -cnotmatch $allowed) {
            [Console]::Error.WriteLine("Index entry $entry - unexpected file")
            exit 1
        }
        $blob = Read-GitText @('cat-file', 'blob', $oid)
        $line = 0
        foreach ($text in ($blob -split '\r\n?|\n')) {
            $line++
            foreach ($rule in $rules.GetEnumerator()) {
                if ($text -match $rule.Value) {
                    [Console]::Error.WriteLine("Index entry $entry, line $line - $($rule.Key)")
                    exit 1
                }
            }
        }
    }
} catch {
    [Console]::Error.WriteLine("Index entry $entry - unreadable Git data, invalid UTF-8, link or unmerged file")
    exit 1
}
Write-Output "Public index check passed ($entry files)."
