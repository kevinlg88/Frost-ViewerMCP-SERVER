param([string]$KeyFile = (Join-Path $env:USERPROFILE '.frost-viewer\release\update-signing-key.pem'))
$ErrorActionPreference = 'Stop'

if (Test-Path -LiteralPath $KeyFile) { throw "A key already exists in $KeyFile. Nothing was changed." }
$folder = Split-Path -Parent $KeyFile
New-Item -ItemType Directory -Force -Path $folder | Out-Null
& icacls $folder /inheritance:r /grant:r "$([Security.Principal.WindowsIdentity]::GetCurrent().Name):(OI)(CI)F" 'SYSTEM:(OI)(CI)F' | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'The key folder could not be restricted to this account.' }
$public = & "$PSScriptRoot/sign-release.ps1" -NewTestKey $KeyFile

$file = Join-Path (Split-Path -Parent $PSScriptRoot) 'crates/aurora-updater/src/signature.rs'
$source = [IO.File]::ReadAllText($file)
$newline = if ($source.Contains("`r`n")) { "`r`n" } else { "`n" }
$block = "// release-keys-begin$newline    // Frost Viewer, $(Get-Date -Format 'yyyy-MM-dd')$newline    `"$public`",$newline    // release-keys-end"
$changed = [regex]::Replace($source, '(?s)// release-keys-begin.*?// release-keys-end', $block, 1)
[IO.File]::WriteAllText($file, $changed, (New-Object Text.UTF8Encoding $false))
Write-Output "Private key: $KeyFile (keep a copy off this PC, never in the repository)."
Write-Output "Public key $public written to RELEASE_KEYS."
