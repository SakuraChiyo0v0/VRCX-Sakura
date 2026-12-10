param([string]$Dotnet = 'dotnet')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$revision = '175fb87f95d7b6592965fe3f099883ee2f830316'
$build = Join-Path $repo 'target/kikitan-bridge'
$source = Join-Path $build "kikitan-translator-$revision"
$archive = Join-Path $build "$revision.zip"
$publish = Join-Path $build 'publish'
$resources = Join-Path $repo 'src-tauri/resources/kikitan-bridge'
New-Item -ItemType Directory -Force $build, $resources | Out-Null
if (!(Test-Path -LiteralPath (Join-Path $source 'LICENSE.md'))) {
    Invoke-WebRequest -Uri "https://codeload.github.com/YusufOzmen01/kikitan-translator/zip/$revision" -OutFile $archive
    Expand-Archive -LiteralPath $archive -DestinationPath $build -Force
}
$dotnetHome = Split-Path -Parent (Get-Command -Name $Dotnet -CommandType Application).Source
$project = Join-Path $PSScriptRoot 'kikitan-bridge/KikitanVoice.csproj'
$publishArgs = @(
    'publish', $project, '-c', 'Release', '-r', 'win-x64', '--self-contained', 'true', '-o', $publish
    "-p:KikitanSource=$source", "-p:BaseIntermediateOutputPath=$build/obj/", "-p:BaseOutputPath=$build/bin/"
    '-p:PublishSingleFile=true', '-p:IncludeNativeLibrariesForSelfExtract=true'
    '-p:EnableCompressionInSingleFile=true', '-p:DebugType=None'
)
& $Dotnet @publishArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$exe = Join-Path $publish 'kikitan-voice.exe'
& $exe --self-test
if ($LASTEXITCODE -ne 0) { throw 'Kikitan bridge PCM self-test failed.' }
Copy-Item -LiteralPath $exe -Destination $resources -Force
Copy-Item -LiteralPath (Join-Path $source 'LICENSE.md') -Destination (Join-Path $resources 'LICENSE-Kikitan.md') -Force
Copy-Item -LiteralPath (Join-Path $dotnetHome 'LICENSE.txt') -Destination (Join-Path $resources 'LICENSE-dotnet.txt') -Force
Copy-Item -LiteralPath (Join-Path $dotnetHome 'ThirdPartyNotices.txt') -Destination (Join-Path $resources 'THIRD-PARTY-NOTICES-dotnet.txt') -Force
