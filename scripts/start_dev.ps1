param([switch]$DryRun)

$ErrorActionPreference = 'Stop'
$workspace = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$cache = Join-Path $workspace '.cache'

New-Item -ItemType Directory -Force -Path $cache | Out-Null
Set-Location -LiteralPath $workspace

if (-not (Test-Path -LiteralPath (Join-Path $workspace 'node_modules'))) {
    throw "Frontend dependencies missing. Jalankan 'npm install' terlebih dahulu."
}

$localCargo = Join-Path $cache 'cargo'
$localRustup = Join-Path $cache 'rustup'
if (Test-Path -LiteralPath (Join-Path $localCargo 'bin\cargo.exe')) {
    $env:CARGO_HOME = $localCargo
    $env:RUSTUP_HOME = $localRustup
    $env:PATH = (Join-Path $localCargo 'bin') + ';' + $env:PATH
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust toolchain (cargo) tidak ditemukan. Pasang rustup dari https://rustup.rs/."
}

$lfsModels = @(
    @{ Name = 'LaMa Inpainting'; Path = (Join-Path $workspace 'resources\models\lama\lama_manga.onnx') },
    @{ Name = 'MajimeV2 Detector'; Path = (Join-Path $workspace 'resources\models\majime\MajimeV2.onnx') },
    @{ Name = 'ShimejiV1 Detector'; Path = (Join-Path $workspace 'resources\models\shimeji\ShimejiV1.onnx') }
)
$missingLfs = @()
foreach ($m in $lfsModels) {
    if ((Test-Path -LiteralPath $m.Path) -and ((Get-Item -LiteralPath $m.Path).Length -lt 10240)) {
        $missingLfs += $m.Name
    }
}
if ($missingLfs.Count -gt 0) {
    Write-Warning ("Model berikut masih berupa Git LFS pointer ({0}). Jalankan 'git lfs pull' agar seluruh model AI aktif." -f ($missingLfs -join ', '))
}

$portState = Join-Path $cache 'dev-port.json'
$previousPort = 0
if (Test-Path -LiteralPath $portState) {
    try { $previousPort = [int]((Get-Content -LiteralPath $portState -Raw | ConvertFrom-Json).port) } catch { $previousPort = 0 }
}
if ($previousPort -lt 1024 -or $previousPort -gt 65535) { $previousPort = 0 }
$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $previousPort)
try { $listener.Start() } catch {
    $listener.Stop()
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
}
$port = $listener.LocalEndpoint.Port
$listener.Stop()
[System.IO.File]::WriteAllText($portState, (@{ port = $port } | ConvertTo-Json))

$config = @{ build = @{
    devUrl = "http://127.0.0.1:$port"
    beforeDevCommand = "npm exec -- vite --host 127.0.0.1 --port $port --strictPort"
} } | ConvertTo-Json -Depth 4
$configPath = Join-Path $cache 'dev-config.json'
if (-not (Test-Path -LiteralPath $configPath) -or (Get-Content -LiteralPath $configPath -Raw) -ne $config) {
    [System.IO.File]::WriteAllText($configPath, $config)
}

$env:CARGO_TARGET_DIR = Join-Path $workspace 'src-tauri\target'
$env:npm_config_cache = Join-Path $cache 'npm'
$env:YUCHI_DEV_PORT = [string]$port

Write-Output "YuchiVers Tauri frontend: http://127.0.0.1:$port"
if ($DryRun) { exit 0 }
& npm.cmd run tauri dev -- --config $configPath
exit $LASTEXITCODE
