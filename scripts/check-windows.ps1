# Passive acceptance observations only. Windows PowerShell 5.1; ASCII source.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('before', 'during', 'after')]
    [string]$Mode,
    [Parameter(Mandatory = $true)]
    [string]$BundlePath
)

$failed = $false
$unknown = $false
try {
    $bundle = (Resolve-Path -LiteralPath $BundlePath -ErrorAction Stop).ProviderPath
    if (-not (Test-Path -LiteralPath $bundle -PathType Container)) { throw 'Not a directory' }
    $bundle = [System.IO.Path]::GetFullPath($bundle)
    if ($bundle -ne [System.IO.Path]::GetPathRoot($bundle)) { $bundle = $bundle.TrimEnd('\') }
} catch {
    Write-Host 'FAIL: BundlePath is not an accessible directory.'
    exit 1
}

Write-Host "Mode: $Mode; bundle: $bundle"
$files = @('join.exe', 'easytier-core.exe', 'easytier-cli.exe', 'wintun.dll', 'student-ingress.toml', 'course.json')
foreach ($file in $files) {
    if (Test-Path -LiteralPath (Join-Path $bundle $file) -PathType Leaf) {
        Write-Host "OBSERVED file present: $file"
    } else {
        Write-Host "FAIL: file missing or inaccessible: $file"
        $failed = $true
    }
}

# The course build does not use these capture components. Reject a mixed old/new package.
foreach ($file in @('Packet.dll', 'wpcap.dll', 'WinDivert64.sys')) {
    if (Test-Path -LiteralPath (Join-Path $bundle $file)) {
        Write-Host "FAIL: unexpected capture component: $file; extract a fresh test ZIP."
        $failed = $true
    }
}
try {
    $wintun = Join-Path $bundle 'wintun.dll'
    if ((Get-FileHash -LiteralPath $wintun -Algorithm SHA256 -ErrorAction Stop).Hash -ne 'e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce') {
        Write-Host 'FAIL: Wintun is not the expected upstream binary.'
        $failed = $true
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $wintun -ErrorAction Stop
    if ($signature.Status -ne 'Valid') { throw 'Signature not verified' }
    Write-Host 'OBSERVED: Windows verified the Wintun signature.'
} catch {
    Write-Host 'UNVERIFIED: Windows did not confirm the Wintun signature. Do not bypass driver checks.'
    $unknown = $true
}

# Inspect paths, never terminate or otherwise interact with processes.
$names = @('join.exe', 'easytier-core.exe', 'easytier-cli.exe')
$counts = @{}
foreach ($name in $names) { $counts[$name] = 0 }
try {
    $processes = @(Get-CimInstance -ClassName Win32_Process -ErrorAction Stop | Where-Object { $names -contains $_.Name })
    foreach ($process in $processes) {
        if ([string]::IsNullOrWhiteSpace($process.ExecutablePath)) {
            Write-Host "UNVERIFIED: path unavailable for $($process.Name); it may belong to this bundle. Try an elevated shell."
            $unknown = $true
            continue
        }
        $expected = Join-Path $bundle $process.Name
        if ([string]::Equals($process.ExecutablePath, $expected, [System.StringComparison]::OrdinalIgnoreCase)) {
            $counts[$process.Name]++
            Write-Host "OBSERVED bundle process: $($process.Name) PID $($process.ProcessId)"
        }
    }
} catch {
    Write-Host 'UNVERIFIED: process enumeration failed; try an elevated shell.'
    $unknown = $true
}
foreach ($name in $names) {
    if ($Mode -eq 'during' -and $name -ne 'easytier-cli.exe' -and $counts[$name] -ne 1) {
        Write-Host "FAIL: expected exactly one bundle process: $name; observed $($counts[$name])"
        $failed = $true
    } elseif ($Mode -ne 'during' -and $counts[$name] -gt 0) {
        Write-Host "FAIL: bundle process still running: $name"
        $failed = $true
    }
}
if ($Mode -eq 'during') {
    try {
        $addresses = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction Stop | Where-Object {
            $_.IPAddress -match '^10\.144\.77\.(\d{1,3})$' -and
            [int]$Matches[1] -ge 3 -and [int]$Matches[1] -le 254
        })
        if ($addresses.Count -eq 0) {
            Write-Host 'FAIL: no assigned IPv4 observed in 10.144.77.3-254.'
            $failed = $true
        } else {
            foreach ($address in $addresses) { Write-Host "OBSERVED assigned IPv4: $($address.IPAddress) (interface $($address.InterfaceIndex))" }
        }
    } catch {
        Write-Host 'UNVERIFIED: IPv4 enumeration failed.'
        $unknown = $true
    }
    try {
        if (Test-Connection -ComputerName '10.144.77.1' -Count 1 -Quiet -ErrorAction Stop) {
            Write-Host 'OBSERVED: teacher 10.144.77.1 answered ICMP.'
        } else {
            Write-Host 'FAIL: teacher 10.144.77.1 did not answer ICMP.'
            $failed = $true
        }
    } catch {
        Write-Host 'FAIL: teacher ping failed or could not be performed.'
        $failed = $true
    }
    Write-Host 'UNVERIFIED: address ownership, virtual route, peer status and P2P; ping alone proves none of these.'
} else {
    Write-Host 'UNVERIFIED: offline launches and processes already closed cannot be observed.'
}
Write-Host 'UNVERIFIED: path aliases and unrelated processes are not resolved; manual acceptance is still required.'
if ($failed -or $unknown) {
    Write-Host 'INCOMPLETE/FAIL: one or more checks failed or could not be verified.'
    exit 1
}
Write-Host 'OBSERVATIONS OK: only the checks for this mode passed; this is not full acceptance.'
exit 0
