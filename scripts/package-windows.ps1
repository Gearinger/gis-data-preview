param(
    [Parameter(Mandatory = $true)]
    [string]$GdalDirectory,
    [string]$OsgDirectory = $env:CONDA_PREFIX,
    [switch]$StageOnly,
    [switch]$ExternalWebView
)

$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent $PSScriptRoot
$tauriDirectory = Join-Path $workspace 'src-tauri'
$staging = Join-Path $tauriDirectory 'target/release-resources/gdal'
$gdal = (Resolve-Path -LiteralPath $GdalDirectory).Path
$gdalBin = @($gdal, (Join-Path $gdal 'Library/bin')) | Where-Object {
    Test-Path -LiteralPath (Join-Path $_ 'gdalinfo.exe') -PathType Leaf
} | Select-Object -First 1
if (!$gdalBin) { throw 'gdalinfo.exe was not found in the GDAL directory or Conda Library/bin.' }

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$visualStudio = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$visualStudio) { throw 'Windows x64 MSVC toolchain was not found.' }
$tools = Get-ChildItem -LiteralPath (Join-Path $visualStudio 'VC/Tools/MSVC') -Directory | Sort-Object Name -Descending | Select-Object -First 1
$dumpbin = Join-Path $tools.FullName 'bin/Hostx64/x64/dumpbin.exe'
$redistributable = Get-ChildItem -Path (Join-Path $visualStudio 'VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT') -Directory |
    Sort-Object FullName -Descending | Select-Object -First 1

function Stage-Runtime([string]$binaryDirectory, [string]$destination, [string[]]$files) {
    New-Item -ItemType Directory -Force -Path $destination | Out-Null
    $pending = [System.Collections.Generic.Queue[string]]::new()
    $staged = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($file in $files) { $pending.Enqueue($file) }
    while ($pending.Count) {
        $source = $pending.Dequeue()
        if (!$staged.Add([IO.Path]::GetFileName($source))) { continue }
        Copy-Item -LiteralPath $source -Destination $destination -Force
        $dependencies = & $dumpbin /nologo /dependents $source
        if ($LASTEXITCODE -ne 0) { throw "dumpbin failed for $source" }
        foreach ($line in $dependencies) {
            if ($line -notmatch '^\s+([a-zA-Z0-9_.-]+\.dll)\s*$') { continue }
            $name = $Matches[1]
            $dependency = Join-Path $binaryDirectory $name
            if (!(Test-Path -LiteralPath $dependency) -and $redistributable) {
                $dependency = Join-Path $redistributable.FullName $name
            }
            if (Test-Path -LiteralPath $dependency -PathType Leaf) {
                $pending.Enqueue($dependency)
            } elseif ($name -match '^(MSVCP140|VCRUNTIME140|CONCRT140)') {
                throw "Missing redistributable library: $name"
            }
        }
    }
}
$gdalPrograms = 'gdalinfo.exe', 'gdalwarp.exe', 'gdal_translate.exe', 'ogr2ogr.exe' |
    ForEach-Object { (Get-Item -LiteralPath (Join-Path $gdalBin $_)).FullName }
Stage-Runtime $gdalBin $staging $gdalPrograms

$gdalData = @('gdal-data', 'Library/share/gdal') | ForEach-Object { Join-Path $gdal $_ } |
    Where-Object { Test-Path -LiteralPath $_ -PathType Container } | Select-Object -First 1
if (!$gdalData) { throw 'GDAL data directory was not found.' }
$projData = @('proj9/share', 'proj-data', 'share/proj', 'Library/share/proj') | ForEach-Object { Join-Path $gdal $_ } |
    Where-Object { Test-Path -LiteralPath (Join-Path $_ 'proj.db') } | Select-Object -First 1
if (!$projData) { throw 'proj.db was not found.' }
foreach ($resource in @(@{ Name = 'gdal-data'; Source = $gdalData }, @{ Name = 'proj-data'; Source = $projData })) {
    $destination = Join-Path $staging $resource.Name
    New-Item -ItemType Directory -Force -Path $destination | Out-Null
    Get-ChildItem -LiteralPath $resource.Source | Copy-Item -Destination $destination -Recurse -Force
}

$envBefore = @{ PATH = $env:PATH; GDAL_DATA = $env:GDAL_DATA; PROJ_DATA = $env:PROJ_DATA; PROJ_NETWORK = $env:PROJ_NETWORK }
try {
    $env:PATH = Join-Path $env:SystemRoot 'System32'
    $env:GDAL_DATA = Join-Path $staging 'gdal-data'
    $env:PROJ_DATA = Join-Path $staging 'proj-data'
    $env:PROJ_NETWORK = 'OFF'
    & (Join-Path $staging 'gdalinfo.exe') --version
    if ($LASTEXITCODE -ne 0) { throw 'Bundled GDAL could not start in isolation.' }
    & (Join-Path $staging 'ogr2ogr.exe') --version
    if ($LASTEXITCODE -ne 0) { throw 'Bundled OGR could not start in isolation.' }
} finally {
    foreach ($name in $envBefore.Keys) { Set-Item -Path "Env:$name" -Value $envBefore[$name] }
}

$resources = @{ 'target/release-resources/gdal/' = 'gdal/' }
if ($OsgDirectory) {
    $osgBin = @($OsgDirectory, (Join-Path $OsgDirectory 'Library/bin')) | Where-Object {
        Test-Path -LiteralPath (Join-Path $_ 'osgviewer.exe') -PathType Leaf
    } | Select-Object -First 1
    if (!$osgBin) { throw 'osgviewer.exe was not found in the OpenSceneGraph runtime.' }
    $osgStage = Join-Path $tauriDirectory 'target/release-resources/osg'
    $plugins = @(Get-ChildItem -LiteralPath $OsgDirectory -Recurse -File -Filter 'osgdb_*.dll' |
        Where-Object Name -Match '^osgdb_(osg|osg2|serializers_osg.*|deprecated_osg.*|jpeg|png|dds|tga|bmp|gif|tiff|rgb)\.dll$')
    if (!($plugins | Where-Object Name -eq 'osgdb_osg.dll')) { throw 'Missing OpenSceneGraph OSGB reader.' }
    $viewer = Join-Path $osgBin 'osgviewer.exe'
    Stage-Runtime $osgBin $osgStage (@($viewer) + @($plugins | ForEach-Object FullName))
    $resources['target/release-resources/osg/'] = 'osg/'

    # Exercise the binary reader without opening a window or using Conda's PATH.
    $osgCheck = Join-Path $tauriDirectory 'target/osg-check'
    $converter = Join-Path $osgBin 'osgconv.exe'
    Stage-Runtime $osgBin $osgCheck (@($viewer, $converter) + @($plugins | ForEach-Object FullName))
    $fixture = Join-Path $osgCheck 'fixture.osgt'
    $binary = Join-Path $osgCheck 'fixture.osgb'
    $roundTrip = Join-Path $osgCheck 'roundtrip.osgt'
    @('#Ascii Scene', '#Version 161', '#Generator OpenSceneGraph 3.6.5', 'osg::Group { UniqueID 1 }') | Set-Content -LiteralPath $fixture -Encoding ascii
    $savedPath = $env:PATH
    $savedOsgPath = $env:OSG_LIBRARY_PATH
    try {
        $env:PATH = Join-Path $env:SystemRoot 'System32'
        $env:OSG_LIBRARY_PATH = $osgCheck
        & (Join-Path $osgCheck 'osgconv.exe') $fixture $binary
        if ($LASTEXITCODE -ne 0) { throw 'Bundled OSG binary writer failed.' }
        & (Join-Path $osgCheck 'osgconv.exe') $binary $roundTrip
        if ($LASTEXITCODE -ne 0) { throw 'Bundled OSGB reader failed.' }
    } finally {
        $env:PATH = $savedPath
        $env:OSG_LIBRARY_PATH = $savedOsgPath
    }
}

$webviewMode = if ($ExternalWebView) { 'skip' } else { 'offlineInstaller' }
$config = @{
    bundle = @{
        resources = $resources
        windows = @{ webviewInstallMode = @{ type = $webviewMode } }
    }
}
$configPath = Join-Path $tauriDirectory 'target/windows-release.json'
$config | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $configPath -Encoding utf8
if ($StageOnly) { return }
Push-Location $workspace
try {
    npm.cmd run tauri -- build --bundles nsis --config $configPath
    if ($LASTEXITCODE -ne 0) { throw 'Building the Windows NSIS installer failed.' }
} finally { Pop-Location }

