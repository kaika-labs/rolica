# Cài Rolica trên Windows: tải đúng bản cho máy này, đối chiếu mã kiểm tra, đưa vào máy,
# rồi mở phần cài đặt.
#   irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$from = if ($env:ROLICA_FROM) { $env:ROLICA_FROM } else { 'https://github.com/kaika-labs/rolica/releases/latest/download' }
$arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$cpu = if ($arch -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
$file = "rolica-$cpu-pc-windows-msvc.zip"
$dir = Join-Path ([IO.Path]::GetTempPath()) ('rolica-' + [Guid]::NewGuid())
New-Item -ItemType Directory $dir | Out-Null
try {
    Write-Host "Dang tai Rolica cho Windows $cpu"
    Invoke-WebRequest "$from/$file" -OutFile "$dir\$file" -UseBasicParsing
    Invoke-WebRequest "$from/SHA256SUMS" -OutFile "$dir\SHA256SUMS" -UseBasicParsing
    $want = (Get-Content "$dir\SHA256SUMS" | Where-Object { $_ -match "\s\*?$([regex]::Escape($file))$" }) -split '\s+' | Select-Object -First 1
    $have = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash
    if (-not $want -or $want -ne $have) { throw 'Tep tai ve khong khop ma kiem tra, nen khong cai.' }
    Expand-Archive "$dir\$file" $dir
    & "$dir\rolica.exe" install
    if ($LASTEXITCODE) { throw 'Khong dua duoc Rolica vao may.' }
    & "$env:LOCALAPPDATA\Programs\Rolica\rolica.exe" up
}
finally { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
