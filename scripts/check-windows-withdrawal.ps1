# Windows PowerShell 5.1; course QA only. Never sends credentials or follows redirects.
param(
    [Parameter(Mandatory=$true)][ValidateSet('read','observe')][string]$Mode,
    [string]$Source,
    [ValidateRange(1024,65535)][int]$LoopbackPort  # Optional local fixture, not field evidence.
)
$ErrorActionPreference = 'Stop'
$target = [Net.IPAddress]::Parse('10.144.77.1')
$port = 18080
$bind = $null
if ($LoopbackPort) {
    $target = [Net.IPAddress]::Loopback; $port = $LoopbackPort
    if ($Source) { '{"result":"invalid_source"}'; exit 2 }
    $bind = $target
} elseif ($Source -match '^10\.144\.77\.([1-9][0-9]{0,2})$' -and [int]$Matches[1] -in (3..254)) {
    $bind = [Net.IPAddress]::Parse($Source)
} elseif ($Source -or $Mode -eq 'observe') {
    '{"result":"invalid_source"}'
    exit 2
}

function Open-Probe {
    $client = [Net.Sockets.TcpClient]::new([Net.Sockets.AddressFamily]::InterNetwork)
    $ready = $false
    try {
        # A source binding failure is inconclusive, not proof of revoked access.
        if ($bind) { $client.Client.Bind([Net.IPEndPoint]::new($bind,0)) }
        try {
            $pending = $client.BeginConnect($target,$port,$null,$null)
            try {
                if (!$pending.AsyncWaitHandle.WaitOne(2000)) { return }
                $client.EndConnect($pending)
            } finally { $pending.AsyncWaitHandle.Dispose() }
        } catch {
            if ($_.Exception.GetBaseException() -is [Net.Sockets.SocketException]) { return }
            throw
        }
        $stream = $client.GetStream()
        $stream.WriteTimeout = 2000
        $ready = $true
        return $client
    } finally { if (!$ready) { $client.Dispose() } }
}

function Send-Probe($client) {
    if (!$client) { return 'no_reply' }
    $encoder = [Text.Encoding]::ASCII
    $path = '/probe/' + [guid]::NewGuid().ToString('N')
    $expected = 'course-path-v1:' + $path
    $request = $encoder.GetBytes("GET $path HTTP/1.1`r`nHost: $target`:$port`r`n`r`n")
    $buffer = [byte[]]::new(1024)
    $total = 0
    try {
        $stream = $client.GetStream()
        $stream.Write($request,0,$request.Length)
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($total -lt $buffer.Length -and $clock.ElapsedMilliseconds -lt 2000) {
            $stream.ReadTimeout = [Math]::Max(1,2000-[int]$clock.ElapsedMilliseconds)
            $n = $stream.Read($buffer,$total,$buffer.Length-$total)
            if (!$n) { break }
            $total += $n
            $text = $encoder.GetString($buffer,0,$total)
            $body = $text.IndexOf("`r`n`r`n",[StringComparison]::Ordinal)
            if ($body -lt 0) { continue }
            $header = $text.Substring(0,$body)
            $length = [regex]::Matches($header,'(?im)^Content-Length:[ \t]*(\d+)\r?$')
            if ($header -cnotmatch '^HTTP/1\.[01] 200 ' -or $header -match '(?im)^Transfer-Encoding:' -or
                $length.Count -ne 1 -or $length[0].Groups[1].Value -cne [string]$expected.Length) { break }
            $payload = $text.Substring($body+4)
            if ($payload.Length -ge $expected.Length) {
                if ($payload -ceq $expected) { return 'reply' }
                break
            }
        }
    } catch {
        # A socket without any HTTP bytes can be lost; a broken/mismatched response is not proof.
        $cause = $_.Exception.GetBaseException()
        if ($cause -isnot [IO.IOException] -and $cause -isnot [Net.Sockets.SocketException] -and
            $cause -isnot [InvalidOperationException]) { throw }
    }
    if ($total) { return 'unexpected_response' }
    'no_reply'
}

function Read-Fresh {
    $fresh = Open-Probe
    try { Send-Probe $fresh } finally { if ($fresh) { $fresh.Dispose() } }
}
try {
    if ($Mode -eq 'read') {
        $read = Read-Fresh
        @{read=$read} | ConvertTo-Json -Compress
        exit @{reply=0;no_reply=1;unexpected_response=2}[$read]
    }
    $old = Open-Probe
    try {
        if ((Send-Probe $old) -ne 'reply' -or (Read-Fresh) -ne 'reply') {
            '{"result":"no_baseline"}'; exit 1
        }
        [Console]::Error.WriteLine('Both paths replied. Press Enter only after the teacher confirms issuer ACK.')
        $ack = [Console]::ReadLine()
        if ($null -eq $ack -or $ack.Length -ne 0) { '{"result":"no_ack_marker"}'; exit 1 }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $existing = 'reply'
        do {
            # Never re-open the original TCP socket, even if it is gone.
            if ($existing -eq 'reply') { $existing = Send-Probe $old }
            $fresh = Read-Fresh
            if ('unexpected_response' -in @($existing,$fresh) -or ($existing -ne 'reply' -and $fresh -ne 'reply')) { break }
            Start-Sleep -Milliseconds 250
        } while ($clock.ElapsedMilliseconds -lt 20000)
        @{result='sampled';existing=$existing;fresh=$fresh;elapsed_ms=$clock.ElapsedMilliseconds} | ConvertTo-Json -Compress
        if ($existing -eq 'no_reply' -and $fresh -eq 'no_reply') { exit 0 }
        exit 1
    } finally { if ($old) { $old.Dispose() } }
} catch {
    '{"result":"local_probe_failed"}'
    exit 2
}
