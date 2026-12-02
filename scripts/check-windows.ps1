# Passive acceptance observations only. Windows PowerShell 5.1; ASCII source.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('before', 'during', 'after')]
    [string]$Mode,
    [Parameter(Mandatory = $true)]
    [string]$BundlePath,
    [string]$ExpectedIp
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
# ActiveStore is a local configuration observation, not proof of lease allocation.
# Find-NetRoute returns both the chosen source address and the route. Require both.
function Assert-CourseRoute($Index) {
    $best = @(Find-NetRoute -RemoteIPAddress '10.144.77.1' -ErrorAction Stop)
    $sources = @($best | Where-Object { $_.PSObject.Properties['IPAddress'] })
    $routes = @($best | Where-Object { $_.PSObject.Properties['DestinationPrefix'] })
    if ($Index -le 0 -or $sources.Count -ne 1 -or $routes.Count -ne 1 -or
        $sources[0].IPAddress -ne $ExpectedIp -or $sources[0].InterfaceIndex -ne $Index -or
        $routes[0].InterfaceIndex -ne $Index) {
        throw 'Cannot verify course source and route.'
    }
}

function Read-CourseInterface {
    $addresses = @(Get-NetIPAddress -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop)
    if ($addresses.Count -eq 0) { throw 'No IPv4 snapshot available.' }
    $course = @($addresses | Where-Object {
        $_.InterfaceAlias -eq 'CourseAssistant' -and $_.IPAddress -match '^10\.144\.77\.(\d{1,3})$'
    })
    if ($Mode -ne 'during') {
        if ($course.Count -ne 0) { throw 'Course IPv4 is still configured on CourseAssistant.' }
        return
    }
    $owners = @($addresses | Where-Object { $_.IPAddress -eq $ExpectedIp })
    if ($course.Count -ne 1 -or $owners.Count -ne 1 -or $course[0].IPAddress -ne $ExpectedIp -or
        $course[0].AddressState -ne 'Preferred') {
        throw 'Lease is missing, ambiguous, not preferred or belongs to another interface.'
    }
    return $course[0].InterfaceIndex
}

try {
    if ($Mode -eq 'during') {
        if ($ExpectedIp -notmatch '^10\.144\.77\.([1-9]\d{0,2})$' -or
            [int]$Matches[1] -lt 3 -or [int]$Matches[1] -gt 254) {
            throw 'Supply the exact student lease reported by join.'
        }
        $index = Read-CourseInterface
        Assert-CourseRoute $index
        if (-not (Test-Connection -ComputerName '10.144.77.1' -Count 1 -Quiet -ErrorAction Stop)) {
            throw 'No ICMP reply.'
        }
        if ((Read-CourseInterface) -ne $index) { throw 'Course interface changed during ping.' }
        Assert-CourseRoute $index
        Write-Host "OBSERVED: unique course source $ExpectedIp and route on interface $index before and after teacher ping."
    } else {
        Read-CourseInterface
        Write-Host 'OBSERVED: no course IPv4 on CourseAssistant.'
    }
} catch {
    Write-Host "INCOMPLETE: address/route check did not pass: $($_.Exception.Message)"
    $unknown = $true
}
Write-Host 'UNVERIFIED: route samples are not a bound probe. Check join status, peer path and unrelated network separately.'
Write-Host 'UNVERIFIED: path aliases and unrelated processes are not resolved; manual acceptance is still required.'
if ($failed -or $unknown) {
    Write-Host 'INCOMPLETE/FAIL: one or more checks failed or could not be verified.'
    exit 1
}
Write-Host 'OBSERVATIONS OK: only the checks for this mode passed; this is not full acceptance.'
exit 0
