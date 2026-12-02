# Contract test: deterministic provider fixtures only; never touch OS routes or drivers.
param([switch]$CheckNativeProvider)
$ErrorActionPreference = 'Stop'
if ($CheckNativeProvider) {
    # Read only the local loopback route, not any course or personal network.
    $rows = @(NetTCPIP\Find-NetRoute -RemoteIPAddress '127.0.0.1' -ErrorAction Stop)
    $src = @($rows | Where-Object { $_.PSObject.Properties['IPAddress'] })
    $dst = @($rows | Where-Object { $_.PSObject.Properties['DestinationPrefix'] })
    if ($src.Count -ne 1 -or $dst.Count -ne 1 -or $src[0].IPAddress -ne '127.0.0.1' -or
        $src[0].InterfaceIndex -ne $dst[0].InterfaceIndex) { throw 'Unexpected native loopback route shape.' }
}
$bundle = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$check = Join-Path $PSScriptRoot 'check-windows.ps1'
$lease = '10.144.77.3'
function Address($ip, $alias, $index) {
    [pscustomobject]@{ IPAddress=$ip; InterfaceAlias=$alias; InterfaceIndex=$index; AddressState='Preferred' }
}
function Get-FileHash { @{ Hash='e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce' } }
function Get-AuthenticodeSignature { @{ Status='Valid' } }
function Get-CimInstance {
    if ($stage -eq 'during') {
        foreach ($name in @('join.exe','easytier-core.exe')) {
            [pscustomobject]@{ Name=$name; ExecutablePath=(Join-Path $bundle $name); ProcessId=123 }
        }
    }
}
function Get-NetIPAddress {
    $after = $obs.pings -gt 0
    if ($case -eq 'unreadable' -or ($after -and $case -eq 'unreadable-after')) { throw 'fixture: unavailable' }
    Address '127.0.0.1' 'Loopback' 1
    if ($stage -eq 'during' -or $case -eq 'leftover') {
        if ($case -ne 'foreign-only' -and !($after -and $case -eq 'lost-owner-after')) {
            $index = if ($after -and $case -eq 'recreated-after') { 8 } else { 7 }
            $row = Address $lease 'CourseAssistant' $index
            if ($after -and $case -eq 'tentative-after') { $row.AddressState = 'Tentative' }
            $row
        }
    }
    if ($case -in @('duplicate-owner','foreign-only','unrelated') -or ($after -and $case -eq 'duplicate-after')) {
        Address $lease 'Other' 9
    }
}
function Find-NetRoute {
    $obs.samples++
    $index = if ($case -eq 'wrong-route' -or ($case -eq 'route-changed' -and $obs.samples -eq 2)) { 9 } else { 7 }
    if ($case -ne 'missing-source') {
        $source = if ($case -eq 'wrong-source') { '10.144.77.4' } else { $lease }
        Address $source 'CourseAssistant' 7
    }
    $route = [pscustomobject]@{ DestinationPrefix='10.144.77.0/24'; InterfaceIndex=$index }
    $route
    if ($case -eq 'ambiguous') { $route }
}
function Test-Connection { $obs.pings++; return $case -ne 'no-reply' }
function Observe($stage, $case, $want, $pings, $expected = $lease) {
    $obs = @{ samples=0; pings=0 }
    & $check -Mode $stage -BundlePath $bundle -ExpectedIp $expected 6>$null
    if ($LASTEXITCODE -ne $want -or $obs.pings -ne $pings) { throw "Unexpected result: $stage / $case" }
}
try {
    $null = New-Item -Type Directory -Path $bundle
    foreach ($f in @('join.exe','easytier-core.exe','easytier-cli.exe','wintun.dll','student-ingress.toml','course.json')) {
        $null = New-Item -Type File -Path (Join-Path $bundle $f)
    }
    Observe before unrelated 0 0
    Observe during healthy 0 1
    foreach ($c in @('foreign-only','duplicate-owner','wrong-route','wrong-source','missing-source','ambiguous','unreadable')) {
        Observe during $c 1 0
    }
    Observe during healthy 1 0 '10.144.77.4'
    Observe during healthy 1 0 '10.144.77.2'
    Observe during healthy 1 0 ''
    foreach ($c in @('route-changed','unreadable-after','lost-owner-after','recreated-after','tentative-after','duplicate-after','no-reply')) {
        Observe during $c 1 1
    }
    Observe after leftover 1 0
    Observe after unrelated 0 0
    Observe after unreadable 1 0
    Write-Host 'PASS: Windows checker fixtures (not a Windows networking acceptance test).'
} finally {
    Remove-Item -LiteralPath $bundle -Force -Recurse
}
exit 0
