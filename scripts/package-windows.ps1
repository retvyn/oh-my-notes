param(
    [ValidateSet('', 'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = '',
    [string]$Iscc = 'ISCC.exe',
    [string]$CertificateThumbprint,
    [string]$TimestampUrl = 'http://time.certum.pl',
    [string]$SignTool = 'signtool.exe'
)
$ErrorActionPreference = 'Stop'
if (!$Target) {
    $hostLine = (& rustc -vV | Select-String '^host:\s*(.+)$' | Select-Object -First 1)
    if (!$hostLine) { throw 'Could not detect rustc host target; pass -Target explicitly' }
    $Target = $hostLine.Matches[0].Groups[1].Value.Trim()
}
switch ($Target) {
    'x86_64-pc-windows-msvc' {
        $arch = 'x64'
        $vcArch = 'x64'
        $expectedMachine = [uint16]0x8664
    }
    'aarch64-pc-windows-msvc' {
        $arch = 'arm64'
        $vcArch = 'arm64'
        $expectedMachine = [uint16]0xAA64
    }
    default { throw "Unsupported Windows target: $Target (expected x86_64-pc-windows-msvc or aarch64-pc-windows-msvc)" }
}
function Assert-PeMachine([string]$Path, [uint16]$Expected) {
    $fs = [IO.File]::OpenRead($Path)
    try {
        $br = New-Object IO.BinaryReader($fs)
        if ($br.ReadUInt16() -ne 0x5A4D) { throw "$Path is not a valid PE binary (missing MZ header)" }
        $fs.Seek(0x3C, [IO.SeekOrigin]::Begin) | Out-Null
        $peOffset = $br.ReadInt32()
        $fs.Seek($peOffset, [IO.SeekOrigin]::Begin) | Out-Null
        if ($br.ReadUInt32() -ne 0x00004550) { throw "$Path is not a valid PE binary (missing PE signature)" }
        $machine = $br.ReadUInt16()
        if ($machine -ne $Expected) {
            throw ("{0}: PE machine 0x{1:X4} does not match expected 0x{2:X4} for {3}" -f $Path, $machine, $Expected, $Target)
        }
    } finally { $fs.Dispose() }
}
$root = Split-Path $PSScriptRoot -Parent
$signed = $PSBoundParameters.ContainsKey('CertificateThumbprint')
if ($signed) {
    if ($CertificateThumbprint -notmatch '^[0-9a-fA-F]{40}$') { throw 'Provide the 40-character signing certificate thumbprint' }
    if (!(Test-Path "Cert:\CurrentUser\My\$CertificateThumbprint")) { throw 'Signing certificate not found in CurrentUser\My; connect your token or cloud signing client first' }
    $certificate = Get-Item "Cert:\CurrentUser\My\$CertificateThumbprint"
    $now = Get-Date
    if (!$certificate.HasPrivateKey -or $certificate.NotBefore -gt $now -or $certificate.NotAfter -le $now -or
        '1.3.6.1.5.5.7.3.3' -notin $certificate.EnhancedKeyUsageList.ObjectId.Value) {
        throw 'A valid code-signing certificate with access to its private key is required'
    }
    $timestamp = [uri]$TimestampUrl
    if (!$timestamp.IsAbsoluteUri -or $timestamp.Scheme -notin @('http', 'https') -or $TimestampUrl -match '[\s"$]') {
        throw 'Provide an absolute HTTP(S) RFC 3161 timestamp URL without spaces, quotes or dollar signs'
    }
    $SignTool = (Get-Command $SignTool -CommandType Application).Source
}
$mode = if ($signed) { 'signed' } else { 'unsigned' }
$output = Join-Path $root "dist/windows/$mode"
$stage = Join-Path $output ([guid]::NewGuid().ToString('N'))
Push-Location $root
try {
    # The dist profile (Cargo.toml), minus `strip`: MSVC keeps symbols out of
    # the exe anyway, and stripping would drop the .pdb kept below.
    $env:CARGO_PROFILE_DIST_STRIP = 'none'
    if (!$env:OH_MY_NOTES_COMMIT) {
        if ($env:OH_MY_NOTE_COMMIT) { $env:OH_MY_NOTES_COMMIT = $env:OH_MY_NOTE_COMMIT }
        else {
            $commit = (& git rev-parse --short HEAD 2>$null)
            if ($LASTEXITCODE -eq 0 -and $commit) { $env:OH_MY_NOTES_COMMIT = $commit.Trim() }
        }
    }
    $google = if ($env:OH_MY_NOTES_GOOGLE_DESKTOP_SECRET) { $env:OH_MY_NOTES_GOOGLE_DESKTOP_SECRET } else { $env:OH_MY_NOTE_GOOGLE_DESKTOP_SECRET }
    # omn.exe is crates/cli-shim, which runs oh_my_notes.exe as the command line (src/main.rs `cli_args`).
    & cargo build --profile dist --locked --target $Target -p oh_my_notes -p oh_my_notes_cli_shim
    if ($LASTEXITCODE -ne 0) { throw "Windows build failed for $Target" }
    $targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $distDir = Join-Path $targetRoot "$Target/dist"
    if ($google) {
        foreach ($exe in 'oh_my_notes.exe') {
            # Every 8-byte piece, not the whole string: an x86_64 build may make it from 8-byte immediates.
            $bytes = [IO.File]::ReadAllBytes((Resolve-Path (Join-Path $distDir $exe))); $text = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
            for ($i = 0; $i -lt $google.Length; $i += 8) {
                if (!$text.Contains($google.Substring($i, [Math]::Min(8, $google.Length - $i)))) { throw "$exe was built without the Google sign-in secret (stale build cache?)" }
            }
        }
    }
    $version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item (Join-Path $distDir 'oh_my_notes.exe') $stage -Force
    Copy-Item (Join-Path $distDir 'oh_my_notes_shim.exe') (Join-Path $stage 'omn.exe') -Force
    $runtime = $null
    if ($env:VCToolsRedistDir) {
        $runtime = Get-ChildItem (Join-Path $env:VCToolsRedistDir "$vcArch/Microsoft.VC*.CRT/vcruntime140.dll") -ErrorAction SilentlyContinue | Select-Object -First 1
    }
    if (!$runtime -and $env:VCINSTALLDIR) {
        $runtime = Get-ChildItem (Join-Path $env:VCINSTALLDIR "Redist/MSVC/*/$vcArch/Microsoft.VC*.CRT/vcruntime140.dll") -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
    }
    if (!$runtime) { throw "The redistributable $vcArch vcruntime140.dll was not found (run from a Visual Studio developer shell)" }
    Copy-Item $runtime.FullName $stage -Force
    foreach ($pe in 'oh_my_notes.exe', 'omn.exe', 'vcruntime140.dll') {
        Assert-PeMachine (Join-Path $stage $pe) $expectedMachine
    }
    $compilerArgs = @("/DAppVersion=$version", "/DAppSource=$stage", "/DAppArch=$arch", "/O$stage")
    if ($signed) {
        $signScript = Join-Path $PSScriptRoot 'sign-windows-file.ps1'
        foreach ($exe in 'oh_my_notes.exe', 'omn.exe') {
            & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $signScript -FilePath "$stage/$exe" -CertificateThumbprint $CertificateThumbprint -TimestampUrl $TimestampUrl -SignTool $SignTool
            if ($LASTEXITCODE -ne 0) { throw "Signing $exe failed" }
        }
        # Inno expands $q/$f itself; escape literal dollar signs in local paths.
        $ps = (Get-Command powershell.exe -CommandType Application).Source.Replace('$', '$$')
        $scriptPath = $signScript.Replace('$', '$$')
        $toolPath = $SignTool.Replace('$', '$$')
        $signCommand = '$q{0}$q -NoProfile -ExecutionPolicy Bypass -File $q{1}$q -CertificateThumbprint {2} -TimestampUrl $q{3}$q -SignTool $q{4}$q -FilePath $f' -f $ps, $scriptPath, $CertificateThumbprint, $TimestampUrl, $toolPath
        $compilerArgs += @('/DSigned', "/Sohmynotes=$signCommand")
    }
    & $Iscc @compilerArgs packaging/windows/oh-my-notes.iss
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed' }
    $name = "oh-my-notes-$version-windows-$arch-setup.exe"
    $installer = Join-Path $stage $name
    if ($signed) {
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $signScript -VerifyOnly -FilePath $installer -CertificateThumbprint $CertificateThumbprint -TimestampUrl $TimestampUrl -SignTool $SignTool
        if ($LASTEXITCODE -ne 0) { throw 'Installer signature verification failed' }
    }
    $hash = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText("$installer.sha256", "$hash  $name`n", [System.Text.Encoding]::ASCII)
    Copy-Item $installer, "$installer.sha256" $output -Force
    # The portable ZIP (#565): the same signed programs, run where they are unpacked; portable.txt keeps
    # settings, the folder list, logs and caches in a data folder beside them (crates/core/src/app_dirs.rs).
    # It doesn't update itself (update.rs: no uninstaller beside it); a newer ZIP unpacks over it.
    $zipName = "oh-my-notes-$version-windows-$arch-portable.zip"
    $zipStage = Join-Path $stage 'portable'
    New-Item -ItemType Directory -Force $zipStage | Out-Null
    Copy-Item "$stage/oh_my_notes.exe", "$stage/omn.exe", "$stage/vcruntime140.dll", LICENSE $zipStage -Force
    $marker = "Oh My Notes keeps its settings, folder list, logs and caches in the data folder beside this file,`r`nnot in AppData. Delete this file to use AppData instead.`r`n"
    [System.IO.File]::WriteAllText((Join-Path $zipStage 'portable.txt'), $marker, [System.Text.Encoding]::ASCII)
    $zip = Join-Path $output $zipName
    Remove-Item $zip -Force -ErrorAction SilentlyContinue
    # Deterministic portable ZIP: sorted entry order, fixed UTC timestamp (SOURCE_DATE_EPOCH or HEAD commit time), Optimal compression.
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $epochSec = $null
    if ($env:SOURCE_DATE_EPOCH -match '^\d+$') { $epochSec = [int64]$env:SOURCE_DATE_EPOCH }
    if ($null -eq $epochSec) {
        $gitEpoch = (& git log -1 --format=%ct 2>$null)
        if ($LASTEXITCODE -eq 0 -and $gitEpoch -match '^\d+$') { $epochSec = [int64]$gitEpoch }
    }
    if ($null -eq $epochSec) { $epochSec = 1797408000 }
    $zipTime = [DateTimeOffset]::FromUnixTimeSeconds([Math]::Max($epochSec, 315532800))
    $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        $files = Get-ChildItem -LiteralPath $zipStage -File | Sort-Object -Property Name
        foreach ($f in $files) {
            $entry = $archive.CreateEntry($f.Name, [System.IO.Compression.CompressionLevel]::Optimal)
            $entry.LastWriteTime = $zipTime
            $dst = $entry.Open()
            try {
                $src = [System.IO.File]::OpenRead($f.FullName)
                try { $src.CopyTo($dst) } finally { $src.Dispose() }
            } finally { $dst.Dispose() }
        }
    } finally { $archive.Dispose() }
    $zipHash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText("$zip.sha256", "$zipHash  $zipName`n", [System.Text.Encoding]::ASCII)
    # Debug symbols for the logged panic addresses; kept, not published.
    Copy-Item (Join-Path $distDir 'oh_my_notes.pdb') (Join-Path $output "oh-my-notes-$version-windows-$arch.pdb") -Force
    Write-Output "$mode installer: $(Join-Path $output $name)"
    Write-Output "$mode portable: $zip"
} finally { Pop-Location }
