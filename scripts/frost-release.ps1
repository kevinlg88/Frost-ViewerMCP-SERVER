param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Minimum,
    [string]$Notes,
    [switch]$Publish,
    [string]$KeyFile = (Join-Path $env:USERPROFILE '.frost-viewer\release\update-signing-key.pem')
)
$ErrorActionPreference = 'Stop'
$repository = 'kevinlg88/Frost-ViewerMCP-SERVER'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $repo

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program $($Arguments -join ' ') failed." }
}
function Write-Text {
    param([string]$Path, [string]$Text)
    [IO.File]::WriteAllText($Path, $Text, (New-Object Text.UTF8Encoding $false))
}

if ($Version -notmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$') { throw 'The version must be X.Y.Z.' }
if ($Minimum -and ($Minimum -notmatch '^\d+\.\d+\.\d+$' -or [version]$Minimum -gt [version]$Version)) { throw 'The minimum must be X.Y.Z, up to the version.' }
if (-not (Test-Path -LiteralPath $KeyFile)) { throw "Signing key not found: $KeyFile" }
if (git status --porcelain) { throw 'Commit everything first: the release must match the public source.' }
$tag = "v$Version"
$head = (git rev-parse HEAD).Trim()
$tagged = git rev-parse -q --verify "refs/tags/$tag^{commit}"
if ($tagged -and $tagged.Trim() -ne $head) { throw "$tag already names another commit." }

$name = "Frost-Viewer-$tag-windows-x64"
$out = Join-Path $repo "target\frost-release\$tag"
$zip = Join-Path $out "$name.zip"
$policy = Join-Path $out 'aurora-update-policy.json'
$setup = Join-Path $out "Frost-Viewer-$Version-Setup.exe"
$update = @($zip, "$zip.sha256", "$zip.sha256.sig", $policy, "$policy.sig")
$files = @($setup) + $update
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found (winget install JRSoftware.InnoSetup).' }

if (-not $tagged -or @($files | Where-Object { -not (Test-Path -LiteralPath $_) }).Count) {
    $rust = Join-Path (Split-Path -Parent $repo) 'rust'
    if (Test-Path -LiteralPath $rust) {
        $env:RUSTUP_HOME = Join-Path $rust 'rustup'
        $env:CARGO_HOME = Join-Path $rust 'cargo'
        $env:PATH = "$(Join-Path $rust 'cargo\bin');$env:PATH"
    }
    if (-not (Get-Command cmake -ErrorAction SilentlyContinue)) {
        $cmake = Get-ChildItem "$env:ProgramFiles\Microsoft Visual Studio\*\*", "${env:ProgramFiles(x86)}\Microsoft Visual Studio\*\*" -Directory -ErrorAction SilentlyContinue |
            ForEach-Object { Join-Path $_.FullName 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin' } |
            Where-Object { Test-Path -LiteralPath (Join-Path $_ 'cmake.exe') } | Select-Object -First 1
        if (-not $cmake) { throw 'cmake not found (it comes with the Visual Studio C++ tools).' }
        $env:PATH = "$cmake;$env:PATH"
    }
    if (-not $tagged) { Invoke-Checked git @('tag', '-a', $tag, '-m', "Frost Viewer $tag") }
    $built = $false
    try {
        $env:AURORA_VERSION_TAG = $tag
        Invoke-Checked cargo @('build', '--release', '--locked', '-p', 'aurora-viewer', '--features', 'xr-static-loader')
        $exe = Join-Path $repo 'target\release\aurora-viewer.exe'
        & "$PSScriptRoot/verify-version.ps1" -Exe $exe -Tag $tag

        if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Recurse -Force }
        $folder = Join-Path $out $name
        & "$PSScriptRoot/package.ps1" -Exe $exe -Out $folder
        Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
        $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($file in Get-ChildItem -LiteralPath $folder -Recurse -File) {
                $entry = "$name/" + $file.FullName.Substring($folder.Length + 1).Replace('\', '/')
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, $entry)
            }
        } finally { $archive.Dispose() }
        $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Text "$zip.sha256" "$hash  $name.zip`n"
        $floor = if ($Minimum) { $Minimum } else { $null }
        Write-Text $policy ([ordered]@{ schema = 1; version = $Version; minimum_supported_version = $floor; cache_invalidation_before = $null; settings_reset_before = $null } | ConvertTo-Json)
        & "$PSScriptRoot/sign-release.ps1" -Files "$zip.sha256", $policy -KeyFile $KeyFile
        Invoke-Checked $iscc @('/Qp', "/DVersion=$Version", "/DSource=$folder", "/DOutput=$out", (Join-Path $repo 'packaging\windows\frost-viewer.iss'))
        $built = $true
    } finally {
        Remove-Item Env:AURORA_VERSION_TAG -ErrorAction SilentlyContinue
        if (-not $built -and -not $tagged) { git tag -d $tag | Out-Null }
    }
}
Write-Output "Ready in $out"
if (-not $Publish) {
    Write-Output 'Nothing was published. Run it again with -Publish to publish these files.'
    return
}

if (-not (git branch -r --contains $head | Where-Object { $_ -match '^\s*origin/' })) { throw 'Push the commit first: the release must match the public source.' }
$earlier = @(gh release list --repo $repository --exclude-drafts --json tagName --jq '.[].tagName')
if ($LASTEXITCODE -ne 0) { throw 'The published releases could not be read.' }
$upload = if ($earlier.Count) { $files } else { @($setup) }
$text = Join-Path $out 'notes.md'
$header = [IO.File]::ReadAllText((Join-Path $repo '.github/frost-release-notes-header.md'))
$own = if ($Notes) { [IO.File]::ReadAllText((Resolve-Path -LiteralPath $Notes).Path) } else { '' }
Write-Text $text "$header`n$own"
Invoke-Checked git @('push', 'origin', "refs/tags/$tag")
Invoke-Checked gh (@('release', 'create', $tag) + $upload + @('--repo', $repository, '--title', "Frost Viewer $tag", '--notes-file', $text, '--verify-tag', '--draft'))
Invoke-Checked gh @('release', 'edit', $tag, '--repo', $repository, '--draft=false', '--latest')
Write-Output "Published: https://github.com/$repository/releases/tag/$tag"
