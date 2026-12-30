# Run with Windows PowerShell or pwsh. No Cargo, DXC, NSIS or network required.
$ErrorActionPreference = 'Stop'
$temp = [IO.Path]::GetTempPath()
$fixture = Join-Path $temp ('tequila-package-' + [guid]::NewGuid().ToString('N'))
$packager = Join-Path $fixture 'scripts\build-release.ps1'
$target = Join-Path $fixture 'target'
$core = Join-Path $fixture 'D3D12\D3D12Core.dll'
$packArgs = @{ TargetDir = $target; D3D12Core = $core; SkipBuild = $true; SkipInstaller = $true }

function Set-FixtureFile([string]$Name, [string]$Content) {
    $path = Join-Path $fixture $Name
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
    [IO.File]::WriteAllText($path, $Content)
}

# No commits needed. Leave status to Git so the test exercises its real porcelain output.
function git {
    if ($args[2] -eq 'rev-parse') { return 'a' * 40 }
    & git.exe @args
}

function Assert-PackageFailure([string]$Pattern, [hashtable]$More = @{}) {
    try {
        & $packager @packArgs @More
    } catch {
        if ($_.Exception.Message -notmatch $Pattern) { throw }
        return
    }
    throw "Expected packaging to fail with '$Pattern'."
}

try {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $packager))
    # Stand-ins for the files that are only copied.
    $licenses = [ordered]@{
        'licenses/D3D12MA-LICENSE.txt' = 'crates/larp-gpu/d3d12ma/LICENSE.txt'
        'licenses/D3D12MA-NOTICES.txt' = 'crates/larp-gpu/d3d12ma/NOTICES.txt'
        'licenses/VI-Ultrawide-CREDITS.txt' = 'crates/larp-ultrawide/CREDITS.txt'
        'licenses/libdeflate-LICENSE.txt' = 'native/third-party/libdeflate-1.27/COPYING'
        'licenses/opus-LICENSE.txt' = 'native/third-party/opus-1.5.2/COPYING'
        'licenses/RenoDX-LICENSE.txt' = 'third-party/renodx/LICENSE'
        'licenses/RenoDX4-NOTICE.txt' = 'shaders/reno4/NOTICE.txt'
        'licenses/faster-startup-LICENSE.txt' = 'native/third-party/faster-startup/LICENSE'
        'licenses/NIS-LICENSE.txt' = 'native/crates/tequila-pc/shaders/nis/LICENSE.txt'
        'licenses/OFL-Archivo.txt' = 'launcher/src/fonts/OFL.txt'
        'licenses/OFL-Unbounded.txt' = 'launcher/src/fonts/OFL-Unbounded.txt'
        'licenses/Yellowtail-LICENSE.txt' = 'launcher/src/fonts/LICENSE-Yellowtail.txt'
        'licenses/D3D12-LICENSE.txt' = 'D3D12/LICENSE.txt'
    }
    foreach ($file in @('LICENSE', 'README.md', 'ATTRIBUTION.md', 'scripts/get-runtimes.ps1') + @($licenses.Values)) {
        # (Also that each one is there in the real checkout; Microsoft's comes with its library.)
        if ($file -ne 'D3D12/LICENSE.txt' -and -not (Test-Path -LiteralPath (Join-Path $PSScriptRoot "..\..\$file") -PathType Leaf)) {
            throw "The checkout has no $file."
        }
        Set-FixtureFile $file "fixture $file"
    }
    # The packager with the hash of the stand-in for Microsoft's library in the place of the real one's.
    Set-FixtureFile 'D3D12/D3D12Core.dll' 'fixture library'
    $source = [IO.File]::ReadAllText((Join-Path $PSScriptRoot '..\build-release.ps1'))
    $realHash = '70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0'
    if ([regex]::Matches($source, $realHash).Count -ne 1) { throw 'Expected the hash of D3D12Core.dll once in build-release.ps1.' }
    Set-FixtureFile 'scripts/build-release.ps1' $source.Replace($realHash, (Get-FileHash -LiteralPath $core -Algorithm SHA256).Hash)
    $package = 'name = "tequila-launcher"' + "`n" + 'version = "1.2.3"'
    $lock = 'launcher/src-tauri/Cargo.lock'
    Set-FixtureFile 'launcher/src-tauri/Cargo.toml' "[package]`n$package"
    Set-FixtureFile $lock "version = 4`n[[package]]`n$package"
    Set-FixtureFile 'Cargo.toml' "[workspace.package]`nversion = `"1.2.3`""
    Set-FixtureFile 'native/crates/tequila-overlay/Cargo.toml' "[package]`nversion = `"1.2.3`""
    Set-FixtureFile 'launcher/package.json' '{"version":"1.2.3"}'
    Set-FixtureFile 'launcher/src-tauri/tauri.conf.json' '{"version":"1.2.3"}'
    Set-FixtureFile 'CHANGELOG.md' "## Unreleased`n## 1.2.3 - Example"
    $pins = 'launcher/src-tauri/src/pcsetup.rs'
    Set-FixtureFile $pins 'const PACK_SHA256: &str = "0";'
    $rust = 'crates/larp-gpu/src/retired_shaders.rs'
    $list = 'const RETIRED: &[&str] = &['
    Set-FixtureFile $rust ($list + " // ignored`n" + '"aaaaaaaaaaaaaaaa.pixel",];')
    $shadow = '191ecaed66eea3b1.compute'
    $odName = "shader-replace/nvidia-od/$shadow.dxil"
    foreach ($shader in 'aaaaaaaaaaaaaaaa.pixel', 'bbbbbbbbbbbbbbbb.compute', $shadow) {
        Set-FixtureFile "shaders/replace/$shader.hlsl" 'fixture'
        Set-FixtureFile "target/shader-replace/$shader.dxil" ('0' * 32)
    }
    # Checked, but built into tequila.exe and not packaged.
    Set-FixtureFile 'shaders/replace/raw/cccccccccccccccc.compute.hlsl' 'fixture'
    Set-FixtureFile 'target/shader-replace/raw/cccccccccccccccc.compute.dxil' ('0' * 32)
    Set-FixtureFile "target/$odName" ('2' * 32)
    Set-FixtureFile 'target/shader-replace/nvidia-od/bbbbbbbbbbbbbbbb.compute.dxil' 'unrelated'
    $id = 'TEQUILA-BUILD-ID:aaaaaaaaaaaa-20260101000000;'
    Set-FixtureFile 'target/x86_64-pc-windows-msvc/release/tequila.exe' $id
    Set-FixtureFile 'target/launcher/release/tequila-launcher.exe' $id
    Set-FixtureFile 'target/native/x86_64-pc-windows-msvc/release/tequila_native.dll' 'build aaaaaaaaaaaa-20260101000000'
    Set-FixtureFile 'target/native/x86_64-pc-windows-msvc/release/tequila-native.exe' 'fixture'
    & git.exe init --quiet $fixture
    if ($LASTEXITCODE) { throw 'Fixture git init failed.' }
    # Ignore only the baseline files and outputs. New inputs must remain visible.
    $baseline = Get-ChildItem -LiteralPath $fixture -Recurse -File |
        ForEach-Object { $_.FullName.Substring($fixture.Length).Replace('\', '/') }
    Set-FixtureFile '.git/info/exclude' (($baseline + '/dist/') -join "`n")
    foreach ($i in 1..7) { Set-FixtureFile "launcher/src-tauri/icons/icon-$i.png" 'draft' }
    Set-FixtureFile 'dist/TEQUILA-Setup.exe' 'old installer'
    Set-FixtureFile 'dist/tequila-win64.zip' 'old zip'
    Set-FixtureFile 'dist/tequila-win64/README.md' 'old folder'
    $setup = Join-Path $fixture 'dist\TEQUILA-Setup.exe'
    $zip = Join-Path $fixture 'dist\tequila-win64.zip'
    # A missing installer tool must be diagnosed before anything is written.
    $oldNsis = $env:MAKENSIS
    try {
        $env:MAKENSIS = 'missing-' + [guid]::NewGuid().ToString('N') + '.exe'
        try {
            & $packager -TargetDir $target -D3D12Core $core -SkipBuild
            throw 'Expected the installer preflight to fail.'
        } catch {
            if ($_.Exception.Message -notmatch 'MAKENSIS points to') { throw }
        }
    } finally {
        if ($null -eq $oldNsis) { Remove-Item -LiteralPath Env:MAKENSIS -ErrorAction SilentlyContinue }
        else { $env:MAKENSIS = $oldNsis }
    }

    $handle = [IO.File]::Open($setup, 'Open', 'Read', 'None')
    try { Assert-PackageFailure 'TEQUILA-Setup\.exe' } finally { $handle.Dispose() }
    if ([IO.File]::ReadAllText($zip) -ne 'old zip') { throw 'Published zip with locked installer.' }
    if ([IO.File]::ReadAllText((Join-Path $fixture 'dist\tequila-win64\README.md')) -ne 'old folder') {
        throw 'Did not restore the previous folder with locked installer.'
    }
    & {
        # Dot-source only the fixture copy, in an isolated scope, to exercise
        # the real environment helper without invoking cargo, pnpm or NSIS.
        . $packager @packArgs
        $key = 'TEQUILA_FIXTURE_' + [guid]::NewGuid().ToString('N')
        try {
            Invoke-Build $fixture @{ $key = '1' } {
                if ([Environment]::GetEnvironmentVariable($key) -ne '1') { throw 'Variable not set.' }
                $LASTEXITCODE = 0
            }
            if ($null -ne [Environment]::GetEnvironmentVariable($key)) { throw 'Absent variable became empty.' }
            [Environment]::SetEnvironmentVariable($key, 'prior')
            try {
                Invoke-Build $fixture @{ $key = $null } {
                    if ($null -ne [Environment]::GetEnvironmentVariable($key)) { throw 'Variable not removed.' }
                    throw 'Simulated command failure.'
                }
                throw 'Ignored command failure.'
            } catch {
                if ($_.Exception.Message -ne 'Simulated command failure.') { throw }
            }
            if ([Environment]::GetEnvironmentVariable($key) -ne 'prior') { throw 'Variable not restored.' }
        } finally {
            Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue
        }
    }
    if (Test-Path -LiteralPath $setup) { throw 'Stale installer survived.' }
    $sums = [IO.File]::ReadAllText((Join-Path $fixture 'dist\SHA256SUMS.txt')).Trim()
    if ($sums -ne "$((Get-FileHash -LiteralPath $zip).Hash)  tequila-win64.zip") { throw 'Incorrect sums.' }
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $others = @($archive.Entries.FullName -notlike 'shader-replace/*')
        $expected = @('tequila.exe', 'tequila-launcher.exe', 'LICENSE', 'ATTRIBUTION.md', 'README.md', 'CHANGELOG.md', 'scripts/get-runtimes.ps1',
            'native/tequila_native.dll', 'native/tequila-native.exe', 'native/D3D12/D3D12Core.dll') + @($licenses.Keys)
        if (Compare-Object $expected $others) { throw "Unexpected packaged files: $others" }
        foreach ($name in $licenses.Keys) {
            $reader = [IO.StreamReader]::new($archive.GetEntry($name).Open())
            try {
                if ($reader.ReadToEnd() -ne "fixture $($licenses[$name])") { throw "Wrong text in $name." }
            } finally { $reader.Dispose() }
        }
        $shaders = @($archive.Entries.FullName -like 'shader-replace/*')
        $expected = @('shader-replace/bbbbbbbbbbbbbbbb.compute.dxil', "shader-replace/$shadow.dxil", $odName)
        if (Compare-Object $expected $shaders) {
            throw "Unexpected packaged shaders: $shaders"
        }
        $reader = [IO.StreamReader]::new($archive.GetEntry($odName).Open())
        try {
            if ($reader.ReadToEnd() -ne ('2' * 32)) { throw 'Wrong Blackwell shader in ZIP.' }
        } finally { $reader.Dispose() }
    } finally { $archive.Dispose() }

    # Another shader pack than the launcher knows is told of with its fingerprints, and packaged all the same.
    $told = $null
    & $packager @packArgs -WarningVariable told -WarningAction SilentlyContinue
    if ("$told" -notmatch 'PACK_SHA256 = [0-9a-f]{64}, PACK_OD_SHA256 = [0-9a-f]{64}') { throw "Expected stale fingerprints, got: $told" }

    $odPath = Join-Path $fixture "target/$odName"
    Remove-Item -LiteralPath $odPath
    Assert-PackageFailure 'not with -AllowDirty or -SkipBuild' @{ Official = $true }
    Assert-PackageFailure 'nvidia-od'
    Set-FixtureFile "target/$odName" 'short'
    Assert-PackageFailure 'nvidia-od.*incomplete or stale'
    Set-FixtureFile "target/$odName" ('2' * 32)
    [IO.File]::SetLastWriteTimeUtc($odPath, [DateTime]::UtcNow.AddDays(-1))
    Assert-PackageFailure 'nvidia-od.*incomplete or stale'
    Set-FixtureFile "target/$odName" ('2' * 32)
    $extra = 'dist/tequila-win64/shader-replace/nvidia-od/bbbbbbbbbbbbbbbb.compute.dxil'
    Set-FixtureFile $extra 'user file'
    Assert-PackageFailure 'Move .*nvidia-od.*bbbbbbbbbbbbbbbb'
    Remove-Item -LiteralPath (Join-Path $fixture $extra)
    & $packager @packArgs

    Set-FixtureFile $lock ("[[package]]`n$package" -replace '1\.2\.3', '1.2.4')
    Assert-PackageFailure 'Versions disagree: .*Cargo\.lock=1\.2\.4'
    Set-FixtureFile $lock ("[[package]]`n$package" -replace 'tequila-launcher', 'other')
    Assert-PackageFailure 'Expected one tequila-launcher package'
    Set-FixtureFile $lock "[[package]]`n$package"
    Set-FixtureFile 'launcher/package.json' '{}'
    Assert-PackageFailure 'Versions disagree'
    Set-FixtureFile 'launcher/package.json' '{"version":"1.2.3"}'
    foreach ($bad in 'missing', "$list];", ($list + '"aaaaaaaaaaaaaaaa.pixel", UNKNOWN];')) {
        Set-FixtureFile $rust $bad
        Assert-PackageFailure 'RETIRED'
    }
    Set-FixtureFile $rust ($list + '"aaaaaaaaaaaaaaaa.pixel"];')
    Set-FixtureFile 'launcher/src-tauri/icons/icon-8.png' 'unexpected'
    Assert-PackageFailure '\?\? launcher/src-tauri/icons/icon-8\.png'
    Remove-Item -LiteralPath (Join-Path $fixture 'launcher/src-tauri/icons/icon-8.png')
    Set-FixtureFile 'shaders/replace/local.hlsli' 'untracked'
    Assert-PackageFailure '\?\? shaders/replace/local\.hlsli'
    Set-FixtureFile 'target/shader-replace/bbbbbbbbbbbbbbbb.compute.dxil' ('1' * 32)
    Set-FixtureFile "target/shader-replace/$shadow.dxil" ('0' * 32)
    Set-FixtureFile "target/$odName" ('2' * 32)
    Set-FixtureFile 'target/shader-replace/raw/cccccccccccccccc.compute.dxil' ('0' * 32)
    & $packager @packArgs -AllowDirty
    Write-Host 'Release packaging checks passed.'
} finally {
    if ((Test-Path -LiteralPath $fixture) -and (Resolve-Path -LiteralPath $fixture).ProviderPath -eq $fixture -and
        $fixture.StartsWith($temp, [StringComparison]::OrdinalIgnoreCase)) {
        Remove-Item -LiteralPath $fixture -Recurse -Force
    }
}
