param([switch]$DryRun)

$ErrorActionPreference = 'Stop'
$workspace = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$cache = Join-Path $workspace '.cache'
$temp = Join-Path $cache 'tmp'

New-Item -ItemType Directory -Force -Path $cache, $temp | Out-Null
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

$lamaModel = Join-Path $workspace 'resources\models\lama\lama_manga.onnx'
if ((Test-Path -LiteralPath $lamaModel) -and ((Get-Item -LiteralPath $lamaModel).Length -lt 10240)) {
    Write-Warning "Model LaMa terlihat masih berupa Git LFS pointer. Jalankan 'git lfs pull' agar inpainting LaMa aktif."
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
$env:TEMP = $temp
$env:TMP = $temp
$env:YUCHI_DEV_PORT = [string]$port

Write-Output "YuchiVers Tauri frontend: http://127.0.0.1:$port"
if ($DryRun) { exit 0 }
& npm.cmd run tauri dev -- --config $configPath
exit $LASTEXITCODE
