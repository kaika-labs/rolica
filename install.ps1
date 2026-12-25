# Installs Rolica on Windows: fetches the build for this computer, compares it with its
# checksum, puts it in place and opens the setup. No administrator rights needed.
#   irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex
# That is for Windows PowerShell and PowerShell 7. In the old Command Prompt:
#   powershell -c "irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
# Vietnamese unless this computer clearly speaks something else. Without accents, as old windows cannot show them.
$vi = (Get-UICulture).TwoLetterISOLanguageName -in 'vi', 'iv'
function Say($a, $b) { if ($vi) { $a } else { $b } }
$from = if ($env:ROLICA_FROM) { $env:ROLICA_FROM } else { 'https://github.com/kaika-labs/rolica/releases/latest/download' }
$arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$cpu = if ($arch -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
$file = "rolica-$cpu-pc-windows-msvc.zip"
$dir = Join-Path ([IO.Path]::GetTempPath()) ('rolica-' + [Guid]::NewGuid())
New-Item -ItemType Directory $dir | Out-Null
try {
    Write-Host (Say "Dang tai Rolica cho Windows $cpu" "Fetching Rolica for Windows $cpu")
    Invoke-WebRequest "$from/$file" -OutFile "$dir\$file" -UseBasicParsing
    Invoke-WebRequest "$from/SHA256SUMS" -OutFile "$dir\SHA256SUMS" -UseBasicParsing
    $want = (Get-Content "$dir\SHA256SUMS" | Where-Object { $_ -match "\s\*?$([regex]::Escape($file))$" }) -split '\s+' | Select-Object -First 1
    $have = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash
    if (-not $want -or $want -ne $have) { throw (Say 'Tep tai ve khong khop ma kiem tra, nen khong cai.' 'The file does not match its checksum, so it was not installed.') }
    Expand-Archive "$dir\$file" $dir
    & "$dir\rolica.exe" install
    if ($LASTEXITCODE) { throw (Say 'Khong dua duoc Rolica vao may.' 'Rolica could not be put in place.') }
    & "$env:LOCALAPPDATA\Programs\Rolica\rolica.exe" up
}
finally { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
