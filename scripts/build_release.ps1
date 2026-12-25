param([switch]$SkipBuild, [switch]$Bundle)

$ErrorActionPreference = 'Stop'
$workspace = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Set-Location -LiteralPath $workspace

if (-not (Test-Path -LiteralPath (Join-Path $workspace 'node_modules'))) {
    throw "Frontend dependencies missing. Jalankan 'npm install' terlebih dahulu."
}

$localCargo = Join-Path $workspace '.cache\cargo'
$localRustup = Join-Path $workspace '.cache\rustup'
$useOfflineCargo = Test-Path -LiteralPath (Join-Path $localCargo 'bin\cargo.exe')
if ($useOfflineCargo) {
    $env:CARGO_HOME = $localCargo
    $env:RUSTUP_HOME = $localRustup
    $env:PATH = (Join-Path $localCargo 'bin') + ';' + $env:PATH
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust toolchain (cargo) tidak ditemukan. Pasang rustup dari https://rustup.rs/."
}

$env:CARGO_TARGET_DIR = Join-Path $workspace 'src-tauri\target'
$env:npm_config_cache = Join-Path $workspace '.cache\npm'
$env:TEMP = Join-Path $workspace '.cache\tmp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Force -Path $env:TEMP | Out-Null

if (-not $SkipBuild) {
    $tauriArgs = @('run', 'tauri', 'build')
    if (-not $Bundle -and $useOfflineCargo) {
        $tauriArgs += @('--', '--no-bundle', '--', '--offline')
    } elseif (-not $Bundle) {
        $tauriArgs += @('--', '--no-bundle')
    } elseif ($useOfflineCargo) {
        $tauriArgs += @('--', '--', '--offline')
    }
    & npm.cmd @tauriArgs
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
}

$exeSource = Join-Path $workspace 'src-tauri\target\release\YuchiVers.exe'
if (-not (Test-Path -LiteralPath $exeSource)) {
    throw "Binary release tidak ditemukan di $exeSource."
}

$stageDir = Join-Path $workspace 'releases\YuchiVers-portable'
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
Copy-Item -LiteralPath $exeSource -Destination (Join-Path $stageDir 'YuchiVers.exe') -Force

$dmlSource = Join-Path $workspace 'src-tauri\target\release\DirectML.dll'
if (Test-Path -LiteralPath $dmlSource) {
    $dmlItem = Get-Item -LiteralPath $dmlSource
    $dmlReal = if ($dmlItem.LinkType -and $dmlItem.Target) { @($dmlItem.Target)[0] } else { $dmlSource }
    if (Test-Path -LiteralPath $dmlReal) {
        Copy-Item -LiteralPath $dmlReal -Destination (Join-Path $stageDir 'DirectML.dll') -Force
    }
}

$yuiIconSource = Join-Path $workspace 'src-tauri\icons\yui-file.ico'
if (Test-Path -LiteralPath $yuiIconSource) {
    $iconsDest = Join-Path $stageDir 'icons'
    New-Item -ItemType Directory -Force -Path $iconsDest | Out-Null
    Copy-Item -LiteralPath $yuiIconSource -Destination (Join-Path $iconsDest 'yui-file.ico') -Force
}

$modelsSource = Join-Path $workspace 'resources\models'
if (Test-Path -LiteralPath $modelsSource) {
    $modelsDest = Join-Path $stageDir 'resources\models'
    New-Item -ItemType Directory -Force -Path $modelsDest | Out-Null
    Copy-Item -Path (Join-Path $modelsSource '*') -Destination $modelsDest -Recurse -Force
}

$exeStaged = Join-Path $stageDir 'YuchiVers.exe'
$shortcutFile = Join-Path $workspace 'YuchiVers.lnk'
$shortcutShell = New-Object -ComObject WScript.Shell
$shortcut = $shortcutShell.CreateShortcut($shortcutFile)
$shortcut.TargetPath = $exeStaged
$shortcut.WorkingDirectory = $stageDir
$shortcut.Description = 'YuchiVers Local Release (Pure Rust + Tauri v2)'
$shortcut.Save()

Write-Output "Staged portable release: $exeStaged"
Write-Output "Shortcut updated: $shortcutFile"
