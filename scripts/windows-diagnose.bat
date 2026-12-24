@echo off
setlocal
set "NARU_SELF=%~f0"
echo Checking NARu-paint. Windows will open and close by themselves. Please wait about 40 seconds.
powershell -NoProfile -Command "$t = [IO.File]::ReadAllText($env:NARU_SELF); Invoke-Expression ($t.Substring($t.LastIndexOf('#POWERSHELL') + 11))"
if not defined CI pause
exit /b

#POWERSHELL
$here = Split-Path $env:NARU_SELF
$log = Join-Path ([IO.Path]::GetTempPath()) 'naru-paint-error.txt'
$result = Join-Path $here 'naru-paint-result.txt'

function Show-Log {
    if (Test-Path -LiteralPath $log) { '  log:'; Get-Content -LiteralPath $log -Encoding UTF8 | ForEach-Object { "    $_" } }
}

function Invoke-Check {
    $start = Get-Date
    "Windows: $([Environment]::OSVersion.Version)"
    Get-CimInstance Win32_VideoController | ForEach-Object { "GPU: $($_.Name) / $($_.DriverVersion)" }
    $exe = Get-ChildItem -LiteralPath $here -Filter naru-paint.exe | Select-Object -First 1
    if (-not $exe) {
        $places = 'Downloads', 'Desktop', 'OneDrive\Desktop' | ForEach-Object { Join-Path $HOME $_ } | Where-Object { Test-Path -LiteralPath $_ }
        $exe = Get-ChildItem -LiteralPath $places -Recurse -Filter naru-paint.exe -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
    }
    if (-not $exe) { 'naru-paint.exe was not found. Put this file next to it and try again.'; return }
    "Program: $($exe.Directory.Name) / $($exe.Length) bytes"
    'Before:'; Show-Log
    foreach ($backend in 'auto', 'dx12', 'vulkan', 'gl') {
        if (Test-Path -LiteralPath $log) { Remove-Item -LiteralPath $log }
        if ($backend -eq 'auto') { $env:WGPU_BACKEND = $null } else { $env:WGPU_BACKEND = $backend }
        $app = Start-Process -FilePath $exe.FullName -PassThru
        $null = $app.Handle
        if ($app.WaitForExit(8000)) {
            '{0}: closed, code 0x{1:X8}' -f $backend, $app.ExitCode
        } else {
            $app.Refresh()
            "${backend}: open, responding: $($app.Responding)"
            Stop-Process -InputObject $app
        }
        Show-Log
    }
    Start-Sleep -Seconds 2
    'Crash records:'
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error'; StartTime = $start.AddHours(-3) } -ErrorAction SilentlyContinue |
        Where-Object { $_.Properties[0].Value -like 'naru-paint*' } |
        ForEach-Object { "  $($_.TimeCreated.ToString('HH:mm:ss')) module $($_.Properties[3].Value) $($_.Properties[4].Value), code $($_.Properties[6].Value), offset $($_.Properties[7].Value)" }
}

$text = (Invoke-Check 2>&1 | Out-String -Width 400)
if ($env:USERNAME) { $text = $text.Replace("\$env:USERNAME\", '\<user>\') }
[IO.File]::WriteAllText($result, $text)
$text
if (-not $env:CI) { Start-Process notepad.exe -ArgumentList "`"$result`"" }
