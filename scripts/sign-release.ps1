#requires -Version 7.2
# Sign a separate distribution copy. Never alter a running app or a Cargo artifact.
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][uri]$TimestampUrl
)
$ErrorActionPreference = 'Stop'
if (!$TimestampUrl.IsAbsoluteUri -or $TimestampUrl.Scheme -notin 'http','https' -or $TimestampUrl.UserInfo) {
    throw 'Specify the RFC 3161 timestamp URL from the signing provider.'
}
$root = Split-Path -Parent $PSScriptRoot
$name = 'cooper-desk.exe'
$inputFile = Get-Item -LiteralPath (Join-Path $root "target/release/$name")
if ($inputFile.LinkType -eq 'SymbolicLink' -or $inputFile.VersionInfo.OriginalFilename -cne $name -or
    $inputFile.VersionInfo.ProductName -cne 'CooperDesk') {
    throw 'Build the desktop release before signing.'
}
if (!$PSCmdlet.ShouldProcess($name, 'Sign a copy with Authenticode and request an RFC 3161 timestamp')) { return }
$cert = Get-ChildItem -Path Cert:\CurrentUser\My -CodeSigningCert |
    Where-Object { $_.Thumbprint -eq $Thumbprint -and $_.HasPrivateKey -and
        $_.NotBefore -le (Get-Date) -and $_.NotAfter -gt (Get-Date) }
if (!$cert) { throw 'A matching, current code signing certificate with its private key is required.' }
$sdk = Join-Path $([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits/10/bin'
$tool = Get-ChildItem -Path (Join-Path $sdk '*/x64/signtool.exe') -File |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$tool) { throw 'Install Windows SDK SignTool first.' }
$directory = Join-Path $root 'target/signed'
[void][IO.Directory]::CreateDirectory($directory)
if ((Get-Item -LiteralPath $directory).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'The output directory must be a local directory.'
}
$temp = Join-Path $directory ([guid]::NewGuid().ToString('N') + '.exe')
try {
    [IO.File]::Copy($inputFile.FullName, $temp, $false)
    & $tool.FullName sign /s My /sha1 $Thumbprint /fd SHA256 /tr $TimestampUrl.AbsoluteUri /td SHA256 $temp
    if ($LASTEXITCODE -ne 0) { throw 'Signing or timestamping failed.' }
    & $tool.FullName verify /pa /all /tw $temp
    if ($LASTEXITCODE -ne 0) { throw 'Signature verification failed.' }
    $result = Get-AuthenticodeSignature -LiteralPath $temp
    if ($result.Status -ne 'Valid' -or $result.SignerCertificate.Thumbprint -ne $Thumbprint -or
        !$result.TimeStamperCertificate) { throw 'Signer or timestamp check failed.' }
    [IO.File]::Move($temp, (Join-Path $directory $name), $true)
    Write-Output "Verified signed release in target/signed/$name"
} finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
}
