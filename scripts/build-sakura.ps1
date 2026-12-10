$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$revision = '175fb87f95d7b6592965fe3f099883ee2f830316'
$uri = "https://raw.githubusercontent.com/YusufOzmen01/kikitan-translator/$revision/KikitanTranslator.Base/Utility/Constants.cs"
$source = (Invoke-WebRequest -Uri $uri -TimeoutSec 15 -MaximumRetryCount 2).Content
$client = [regex]::Match($source, '\bBING_TRUSTED_TOKEN\s*=\s*"([0-9a-fA-F]{32})"')
$version = [regex]::Match($source, '\bBING_MS_VERSION\s*=\s*"([0-9]+-[0-9.]+)"')
if (!$client.Success -or !$version.Success) {
    throw 'Could not read the Kikitan client values from the pinned source.'
}
try {
    $env:SAKURA_KIKITAN_CLIENT = $client.Groups[1].Value
    $env:SAKURA_KIKITAN_CLIENT_VERSION = $version.Groups[1].Value
    $config = Join-Path $repo 'src-tauri/tauri.sakura.conf.json'
    & npm run tauri -- build --features sakura-build --config $config --no-sign -- --locked --config profile.release.lto=false
    exit $LASTEXITCODE
} finally {
    Remove-Item Env:SAKURA_KIKITAN_CLIENT, Env:SAKURA_KIKITAN_CLIENT_VERSION -ErrorAction SilentlyContinue
}