param(
    [Parameter(Mandatory)] [string] $Msi,
    [Parameter(Mandatory)] [string] $Version
)

$ErrorActionPreference = 'Stop'
$msiPath = (Resolve-Path $Msi).Path
$installDir = Join-Path $env:LOCALAPPDATA 'GitUI Trial'
$exe = Join-Path $installDir 'gitui.exe'

function Invoke-Msi([string] $Operation) {
    $log = "$msiPath.$Operation.log"
    $arguments = "/$Operation `"$msiPath`" /qn /norestart /l*v `"$log`""
    $process = Start-Process msiexec.exe -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        Get-Content $log -Tail 30
        throw "msiexec /$Operation failed: $($process.ExitCode)"
    }
}

function Get-UserPath {
    [Environment]::GetEnvironmentVariable('Path', 'User')
}

$originalPath = Get-UserPath
Invoke-Msi i
try {
    $userPath = Get-UserPath
    if (-not (($userPath -split ';').TrimEnd('\') -contains $installDir)) {
        throw 'The installer did not add GitUI to the user PATH.'
    }

    $env:Path = "$env:Path;$userPath"
    if ((Get-Command gitui.exe -CommandType Application).Source -ne $exe) {
        throw 'gitui.exe did not resolve to the installed executable.'
    }

    $stdout = "$msiPath.version.txt"
    $process = Start-Process gitui.exe -ArgumentList '--version' -NoNewWindow -Wait -PassThru -RedirectStandardOutput $stdout
    if ($process.ExitCode -ne 0 -or (Get-Content $stdout -Raw).Trim() -ne $Version) {
        throw "gitui.exe --version did not report $Version."
    }
} finally {
    Invoke-Msi x
}

if ((Test-Path $exe) -or (Get-UserPath) -cne $originalPath) {
    throw 'Uninstall did not remove gitui.exe and restore the user PATH.'
}
