$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $version = (Get-Content src-tauri/tauri.conf.json -Raw | ConvertFrom-Json).version
    $npmVersion = (Get-Content package.json -Raw | ConvertFrom-Json).version
    if ($version -ne $npmVersion) { throw 'Frontend and Tauri versions do not match.' }
    if ($env:GITHUB_REF_TYPE -eq 'tag' -and $env:GITHUB_REF_NAME -ne "v$version") {
        throw "Release tag must match v$version."
    }

    $gdalRoot = $env:CONDA_PREFIX
    if (!$gdalRoot) { throw 'The GDAL build environment must be active.' }
    ./scripts/package-windows.ps1 -GdalDirectory $gdalRoot -StageOnly
    $runtime = Join-Path $root 'src-tauri/target/release-resources/gdal'
    $env:GIS_PREVIEW_GDAL_BIN = $runtime
    $env:GDAL_DATA = Join-Path $runtime 'gdal-data'
    $env:PROJ_DATA = Join-Path $runtime 'proj-data'

    cargo test --locked --manifest-path src-tauri/Cargo.toml -- --include-ignored
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    ./scripts/package-windows.ps1 -GdalDirectory $gdalRoot -ExternalWebView

    $installer = @(Get-ChildItem -Path src-tauri/target/release/bundle/nsis -Filter "*_${version}_x64-setup.exe" -File)
    if ($installer.Count -ne 1) { throw "Expected one Windows x64 installer for version $version." }
    $output = Join-Path $root 'src-tauri/target/ci-artifacts'
    New-Item -ItemType Directory -Force -Path $output | Out-Null
    $name = "gis-data-preview-$version-windows-x64-setup.exe"
    $destination = Join-Path $output $name
    Copy-Item -LiteralPath $installer[0].FullName -Destination $destination -Force
    $hash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $name" | Set-Content -LiteralPath (Join-Path $output "$name.sha256") -Encoding ascii
} finally {
    Pop-Location
}

