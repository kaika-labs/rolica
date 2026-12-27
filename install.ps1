# Installs Rolica on Windows: fetches the build for this computer, compares it with its
# checksum, puts it in place and opens the setup. No administrator rights needed.
#   irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex
# That is for Windows PowerShell and PowerShell 7. In the old Command Prompt:
#   powershell -c "irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex"
# Running it again brings the newest version, and says so if that is here already. To install the same one afresh,
# set $env:ROLICA_AGAIN = 1 before.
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
$prog = "$env:LOCALAPPDATA\Programs\Rolica\rolica.exe"
function Get-Part($name) {
    try { Invoke-WebRequest "$from/$name" -OutFile "$dir\$name" -UseBasicParsing; return }
    catch { $why = $_ }
    # While only members may see the project, GitHub's own program gets there, if it is here and signed in.
    if ($from -like '*/kaika-labs/rolica/releases/latest/download' -and (Get-Command gh -ErrorAction SilentlyContinue)) {
        $ErrorActionPreference = 'Continue'
        & gh release download --repo kaika-labs/rolica --pattern $name --dir $dir --clobber 2>&1 | Out-Null
        if ($LASTEXITCODE -eq 0) { return }
    }
    throw (Say "Khong tai duoc $from/$name ($why). Neu du an chi mo cho thanh vien: cai chuong trinh gh cua GitHub, dang nhap bang gh auth login roi thu lai." "Could not fetch $from/$name ($why). If only members may see the project: install GitHub's program gh, sign in with gh auth login and try again.")
}
$done = $false
try {
    if ((Test-Path $prog) -and -not $env:ROLICA_AGAIN) {
        $new = ''
        try { Get-Part 'VERSION'; $new = (Get-Content "$dir\VERSION" -Raw).Trim() } catch { }
        if ($new -and (& $prog --version) -eq "rolica $new") {
            Write-Host (Say "Rolica $new da la ban moi nhat." "Rolica $new is the newest version.")
            # One that does not start is installed afresh below.
            & $prog up
            $done = $LASTEXITCODE -eq 0
        }
    }
    if ($done) { return }
    Write-Host (Say "Dang tai Rolica cho Windows $cpu" "Fetching Rolica for Windows $cpu")
    Get-Part $file
    Get-Part 'SHA256SUMS'
    $want = (Get-Content "$dir\SHA256SUMS" | Where-Object { $_ -match "\s\*?$([regex]::Escape($file))$" }) -split '\s+' | Select-Object -First 1
    $have = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash
    if (-not $want -or $want -ne $have) { throw (Say 'Tep tai ve khong khop ma kiem tra, nen khong cai.' 'The file does not match its checksum, so it was not installed.') }
    Expand-Archive "$dir\$file" $dir
    # The new program does the rest: it keeps a copy of the old one with its data, and goes back to it if anything fails.
    & "$dir\rolica.exe" install
    if ($LASTEXITCODE) { throw (Say 'Khong dua duoc Rolica vao may.' 'Rolica could not be put in place.') }
    & $prog up
}
finally { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
