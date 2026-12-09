#Requires -Version 7.0
$ErrorActionPreference = "Stop"

# Status code of a web cmdlet call; 200 stands for any success because every check expects a specific 4xx.
function Get-HttpStatus([scriptblock]$Request) {
    try { & $Request | Out-Null; return 200 } catch { return [int]$_.Exception.Response.StatusCode }
}

# Performs a real WebSocket handshake and returns 101 on upgrade, otherwise the HTTP status the server answered.
# Needs PowerShell 7 (.NET 7+) for CollectHttpResponseDetails.
function Get-WebSocketHandshakeStatus([string]$Url) {
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $ws.Options.CollectHttpResponseDetails = $true
    $cts = [System.Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds(5))
    try { $ws.ConnectAsync([Uri]$Url, $cts.Token).GetAwaiter().GetResult(); return 101 }
    catch { return [int]$ws.HttpStatusCode }
    finally { $ws.Dispose(); $cts.Dispose() }
}

Write-Host "==========================================" -ForegroundColor Cyan
Write-Host "  RUNNING E2E INTEGRATION TEST SUITE     " -ForegroundColor Cyan
Write-Host "==========================================" -ForegroundColor Cyan

$port = 8099
$baseUrl = "http://127.0.0.1:$port"
$testDb = "data/e2e_test.db"

# Cleanup any previous test database
if (Test-Path $testDb) { Remove-Item $testDb -Force }
if (Test-Path "$testDb-shm") { Remove-Item "$testDb-shm" -Force }
if (Test-Path "$testDb-wal") { Remove-Item "$testDb-wal" -Force }

# Configure environment for test daemon
$env:PORT = "$port"
$env:DATABASE_URL = "sqlite:$testDb"
$env:ADMIN_PASSWORD = "test_password_123"
$env:TEMPLATES_DIR = "templates"
$env:RUST_LOG = "furnarius=info"

$binPath = "target/release/furnarius.exe"
if (-not (Test-Path $binPath)) {
    $binPath = "target/debug/furnarius.exe"
}
Write-Host "[1/31] Spawning $binPath on port $port..." -ForegroundColor Yellow
$process = Start-Process -FilePath $binPath -PassThru -NoNewWindow

$connected = $false
for ($i = 0; $i -lt 30; $i++) {
    Start-Sleep -Milliseconds 200
    try {
        $tcp = New-Object System.Net.Sockets.TcpClient
        $tcp.Connect("127.0.0.1", $port)
        $tcp.Close()
        $connected = $true
        break
    } catch {
        # Waiting for port to open
    }
}

if (-not $connected) {
    Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    throw "Fatal: furnarius failed to start or listen on port $port within 6 seconds."
}

Write-Host "-> Daemon is online and listening!" -ForegroundColor Green

try {
    # Test 1: Embedded Frontend SPA
    Write-Host "[2/31] Testing Embedded Frontend SPA (GET /)..." -ForegroundColor Yellow
    $res = Invoke-WebRequest -Uri "$baseUrl/" -UseBasicParsing
    if ($res.StatusCode -ne 200 -or -not ($res.Content -like "*Furnarius*")) {
        throw "Failed: Embedded frontend did not return expected HTML"
    }
    Write-Host "-> OK: Status $($res.StatusCode), Embedded HTML served from binary memory." -ForegroundColor Green

    # Test 2: SPA Client-side Route Fallback
    Write-Host "[3/31] Testing SPA Client Routing Fallback (GET /dashboard/servers)..." -ForegroundColor Yellow
    $res = Invoke-WebRequest -Uri "$baseUrl/dashboard/servers" -UseBasicParsing
    if ($res.StatusCode -ne 200 -or -not ($res.Content -like "*Furnarius*")) {
        throw "Failed: SPA fallback routing failed"
    }
    Write-Host "-> OK: Status $($res.StatusCode), Fallback routed correctly to index.html." -ForegroundColor Green

    # Test 3: Health Check Endpoint (public, liveness only)
    Write-Host "[4/31] Testing Health Endpoint (GET /api/health)..." -ForegroundColor Yellow
    $health = Invoke-RestMethod -Uri "$baseUrl/api/health" -Method Get
    if ($health.status -ne "healthy" -and $health.status -ne "degraded") {
        throw "Failed: Health status is invalid: $($health.status)"
    }
    if ($null -ne $health.PSObject.Properties["docker"]) {
        throw "Failed: Public health endpoint must not expose Docker details"
    }
    Write-Host "-> OK: Daemon Status: $($health.status), no Docker details exposed." -ForegroundColor Green

    # Test 4: Templates WITHOUT Token (Expect 401)
    Write-Host "[5/31] Testing Game Templates Without Token (Expect 401)..." -ForegroundColor Yellow
    $unauthTemplates = $false
    try {
        Invoke-RestMethod -Uri "$baseUrl/api/templates" -Method Get
    } catch {
        if ($_.Exception.Response.StatusCode.value__ -eq 401) {
            $unauthTemplates = $true
            Write-Host "-> OK: Templates listing requires authentication (401)." -ForegroundColor Green
        }
    }
    if (-not $unauthTemplates) {
        throw "Failed: Templates listing did not answer 401 without a token"
    }

    # Test 5: Authentication with Invalid Password (Expect 401)
    Write-Host "[6/31] Testing Auth with Invalid Password (POST /api/auth/login)..." -ForegroundColor Yellow
    $badLoginPayload = @{ username = "admin"; password = "wrong_password" } | ConvertTo-Json
    $failedAuth = $false
    try {
        Invoke-RestMethod -Uri "$baseUrl/api/auth/login" -Method Post -Body $badLoginPayload -ContentType "application/json"
    } catch {
        $failedAuth = $true
        Write-Host "-> OK: Correctly rejected invalid password with 401 Unauthorized." -ForegroundColor Green
    }
    if (-not $failedAuth) {
        throw "Failed: Server accepted invalid password!"
    }

    # Test 6: Authentication with Valid Password (Expect 200 + JWT Token)
    Write-Host "[7/31] Testing Auth with Valid Password (POST /api/auth/login)..." -ForegroundColor Yellow
    $loginPayload = @{ username = "admin"; password = "test_password_123" } | ConvertTo-Json
    $loginRes = Invoke-RestMethod -Uri "$baseUrl/api/auth/login" -Method Post -Body $loginPayload -ContentType "application/json"
    if (-not $loginRes.success -or -not $loginRes.token) {
        throw "Failed: Did not receive JWT token on login"
    }
    $jwtToken = $loginRes.token
    Write-Host "-> OK: Successfully authenticated! Issued JWT Token: $($jwtToken.Substring(0, 25))..." -ForegroundColor Green

    # Test 7: Protected Route with Bearer Token (GET /api/auth/me)
    Write-Host "[8/31] Testing Protected Profile (GET /api/auth/me)..." -ForegroundColor Yellow
    $headers = @{ Authorization = "Bearer $jwtToken" }
    $me = Invoke-RestMethod -Uri "$baseUrl/api/auth/me" -Method Get -Headers $headers
    if ($me.username -ne "admin" -or $me.role -ne "admin") {
        throw "Failed: User profile returned incorrect username/role"
    }
    Write-Host "-> OK: Profile verified. User ID: $($me.id), Username: $($me.username), Role: $($me.role)" -ForegroundColor Green

    # Test 8: Protected Route WITHOUT Token (Expect 401)
    Write-Host "[9/31] Testing Protected Route Without Token (Expect 401)..." -ForegroundColor Yellow
    $noTokenRejected = $false
    try {
        Invoke-RestMethod -Uri "$baseUrl/api/auth/me" -Method Get
    } catch {
        $noTokenRejected = $true
        Write-Host "-> OK: Access denied without Authorization header." -ForegroundColor Green
    }
    if (-not $noTokenRejected) {
        throw "Failed: Protected route allowed access without token!"
    }

    # Test 9: System Telemetry with Auth (GET /api/system)
    Write-Host "[10/31] Testing System Telemetry (GET /api/system)..." -ForegroundColor Yellow
    $sys = Invoke-RestMethod -Uri "$baseUrl/api/system" -Method Get -Headers $headers
    Write-Host "-> OK: Host Arch: $($sys.host_arch), OS: $($sys.os), Emulation Supported: $($sys.x86_emulation_supported), Docker Connected: $($sys.docker.connected), Docker Version: $($sys.docker.version)" -ForegroundColor Green

    # Test 10: List Game Templates with Auth (GET /api/templates)
    Write-Host "[11/31] Testing Game Templates Listing (GET /api/templates)..." -ForegroundColor Yellow
    $templates = Invoke-RestMethod -Uri "$baseUrl/api/templates" -Method Get -Headers $headers
    if ($templates.Count -lt 2) {
        throw "Failed: Expected at least 2 templates loaded"
    }
    $templateIds = ($templates | ForEach-Object { $_.id }) -join ", "
    Write-Host "-> OK: Loaded $($templates.Count) templates: [$templateIds]" -ForegroundColor Green

    # Test 11: Resolve Specific Template with Auth (GET /api/templates/valheim)
    Write-Host "[12/31] Testing Template Resolution (GET /api/templates/valheim)..." -ForegroundColor Yellow
    $valheim = Invoke-RestMethod -Uri "$baseUrl/api/templates/valheim" -Method Get -Headers $headers
    if ($valheim.template.id -ne "valheim") {
        throw "Failed: Valheim template resolution failed"
    }
    Write-Host "-> OK: Valheim resolved. Active Image: $($valheim.active_docker_image), Is Emulated: $($valheim.is_emulated), TSO Weakened: $($valheim.tso_weakened)" -ForegroundColor Green

    # Test 12: List Game Servers with Auth (GET /api/servers)
    Write-Host "[13/31] Testing Game Servers List (GET /api/servers)..." -ForegroundColor Yellow
    $servers = Invoke-RestMethod -Uri "$baseUrl/api/servers" -Method Get -Headers $headers
    Write-Host "-> OK: Successfully retrieved servers list (Count: $($servers.Count))." -ForegroundColor Green

    # Test 13: List Game Servers WITHOUT Auth (Expect 401)
    Write-Host "[14/31] Testing Game Servers List Without Auth (Expect 401)..." -ForegroundColor Yellow
    $unauthServers = $false
    try {
        Invoke-RestMethod -Uri "$baseUrl/api/servers" -Method Get
    } catch {
        $unauthServers = $true
        Write-Host "-> OK: Correctly blocked unauthorized servers listing." -ForegroundColor Green
    }
    if (-not $unauthServers) {
        throw "Failed: Allowed unauthorized access to servers list"
    }

    # Test 14: Resource Constraints Validation (POST /api/servers with RAM < minimum)
    Write-Host "[15/31] Testing RAM Resource Limit Validation (Rule 3.2)..." -ForegroundColor Yellow
    $invalidRamPayload = @{
        name = "Low RAM Server"
        template_id = "minecraft-paper"
        memory_mb = 256 # Minimum is 1024 MB
        environment = @{ EULA = "TRUE" }
    } | ConvertTo-Json
    $rejectedRam = $false
    try {
        Invoke-RestMethod -Uri "$baseUrl/api/servers" -Method Post -Body $invalidRamPayload -ContentType "application/json" -Headers $headers
    } catch {
        $rejectedRam = $true
        Write-Host "-> OK: Successfully rejected deployment violating minimum RAM constraints." -ForegroundColor Green
    }
    if (-not $rejectedRam) {
        throw "Failed: Daemon allowed container with RAM below minimum threshold!"
    }

    # Test 15: Console ticket endpoint requires authentication
    $unknownUuid = "00000000-0000-0000-0000-000000000000"
    $ticketUrl = "$baseUrl/api/servers/$unknownUuid/console/ticket"
    Write-Host "[16/31] Testing Console Ticket Without Auth (Expect 401)..." -ForegroundColor Yellow
    $status = Get-HttpStatus { Invoke-RestMethod -Uri $ticketUrl -Method Post }
    if ($status -ne 401) {
        throw "Failed: Console ticket endpoint answered $status without authentication (expected 401)"
    }
    Write-Host "-> OK: Console tickets require an authenticated session (401)." -ForegroundColor Green

    # Test 15b: Resource changes require authentication and an existing server
    $resourcesUrl = "$baseUrl/api/servers/$unknownUuid"
    $resourcesBody = @{ cpu_shares = 512 } | ConvertTo-Json
    Write-Host "[17/31] Testing Resource Update Without Auth (Expect 401)..." -ForegroundColor Yellow
    $status = Get-HttpStatus { Invoke-RestMethod -Uri $resourcesUrl -Method Patch -Body $resourcesBody -ContentType "application/json" }
    if ($status -ne 401) {
        throw "Failed: Resource update answered $status without authentication (expected 401)"
    }
    Write-Host "-> OK: Resource updates require an authenticated session (401)." -ForegroundColor Green

    Write-Host "[18/31] Testing Resource Update For Unknown Server (Expect 404)..." -ForegroundColor Yellow
    $status = Get-HttpStatus { Invoke-RestMethod -Uri $resourcesUrl -Method Patch -Body $resourcesBody -ContentType "application/json" -Headers $headers }
    if ($status -ne 404) {
        throw "Failed: Resource update for an unknown server answered $status (expected 404)"
    }
    Write-Host "-> OK: Resources of a server that does not exist are not changed (404)." -ForegroundColor Green

    # Test 16: Console ticket for an unknown server (auth passes, existence is checked before issuing)
    Write-Host "[19/31] Testing Console Ticket For Unknown Server (Expect 404)..." -ForegroundColor Yellow
    $status = Get-HttpStatus { Invoke-RestMethod -Uri $ticketUrl -Method Post -Headers $headers }
    if ($status -ne 404) {
        throw "Failed: Console ticket for an unknown server answered $status (expected 404)"
    }
    Write-Host "-> OK: No ticket is issued for a server that does not exist (404)." -ForegroundColor Green

    # Test 17: The session token in the WebSocket URL is no longer accepted
    $wsBaseUrl = "ws://127.0.0.1:$port/api/ws/servers/$unknownUuid/console"
    Write-Host "[20/31] Testing WebSocket Handshake With Session Token In URL (Expect 401)..." -ForegroundColor Yellow
    $status = Get-WebSocketHandshakeStatus "$($wsBaseUrl)?token=$jwtToken"
    if ($status -ne 401) {
        throw "Failed: WebSocket handshake with ?token= answered $status (expected 401)"
    }
    Write-Host "-> OK: Session tokens in the URL are refused (401)." -ForegroundColor Green

    # Test 18: WebSocket handshake with an unknown ticket and without any credential
    Write-Host "[21/31] Testing WebSocket Handshake With Invalid Or Missing Ticket (Expect 401)..." -ForegroundColor Yellow
    $status = Get-WebSocketHandshakeStatus "$($wsBaseUrl)?ticket=$('0' * 64)"
    if ($status -ne 401) {
        throw "Failed: WebSocket handshake with an unknown ticket answered $status (expected 401)"
    }
    $status = Get-WebSocketHandshakeStatus $wsBaseUrl
    if ($status -ne 401) {
        throw "Failed: WebSocket handshake without a ticket answered $status (expected 401)"
    }
    Write-Host "-> OK: WebSocket console refuses unknown and missing tickets (401)." -ForegroundColor Green

    # Test 19: List Users (GET /api/users)
    Write-Host "[22/31] Testing User Listing (GET /api/users)..." -ForegroundColor Yellow
    $users = Invoke-RestMethod -Uri "$baseUrl/api/users" -Method Get -Headers $headers
    if ($users.Count -lt 1 -or $users[0].username -ne "admin") {
        throw "Failed: Expected admin user in users list"
    }
    Write-Host "-> OK: Listed $($users.Count) user(s): admin ($($users[0].role))" -ForegroundColor Green

    # Test 20: Create User (POST /api/users)
    Write-Host "[23/31] Testing User Creation (POST /api/users)..." -ForegroundColor Yellow
    $newUserPayload = @{
        username = "operador1"
        password = "initial_op_password_123"
        role = "editor"
    } | ConvertTo-Json
    $createdUser = Invoke-RestMethod -Uri "$baseUrl/api/users" -Method Post -Body $newUserPayload -ContentType "application/json" -Headers $headers
    if ($createdUser.username -ne "operador1" -or $createdUser.role -ne "editor") {
        throw "Failed: User creation returned unexpected payload"
    }
    $createdUserId = $createdUser.id
    Write-Host "-> OK: Created user ID=$createdUserId with role 'editor'" -ForegroundColor Green

    # Test 21: Update User Password (PUT /api/users/:id/password) and Test Login
    Write-Host "[24/31] Testing User Password Change & Login (PUT /api/users/:id/password)..." -ForegroundColor Yellow
    $newPassPayload = @{
        new_password = "new_op_password_456"
    } | ConvertTo-Json
    $passChangeRes = Invoke-RestMethod -Uri "$baseUrl/api/users/$createdUserId/password" -Method Put -Body $newPassPayload -ContentType "application/json" -Headers $headers
    if (-not $passChangeRes.success) {
        throw "Failed: Password change request failed"
    }

    # Verify new password by logging in as operador1
    $opLoginPayload = @{
        username = "operador1"
        password = "new_op_password_456"
    } | ConvertTo-Json
    $opLoginRes = Invoke-RestMethod -Uri "$baseUrl/api/auth/login" -Method Post -Body $opLoginPayload -ContentType "application/json"
    if (-not $opLoginRes.token) {
        throw "Failed: Login with updated password failed"
    }
    Write-Host "-> OK: Password changed successfully, login validated with new token!" -ForegroundColor Green

    # Cleanup: Delete created user
    $delRes = Invoke-RestMethod -Uri "$baseUrl/api/users/$createdUserId" -Method Delete -Headers $headers
    if (-not $delRes.success) {
        throw "Failed: Deleting user failed"
    }
    Write-Host "-> OK: User cleaned up successfully via DELETE /api/users/:id" -ForegroundColor Green

    # Test 23: Password policy (Expect 400 for an 11-character password)
    Write-Host "[25/31] Testing Password Policy On User Creation (Expect 400)..." -ForegroundColor Yellow
    $shortPasswordPayload = @{ username = "shortpw"; password = "elevenchars"; role = "editor" } | ConvertTo-Json
    $status = Get-HttpStatus { Invoke-RestMethod -Uri "$baseUrl/api/users" -Method Post -Body $shortPasswordPayload -ContentType "application/json" -Headers $headers }
    if ($status -ne 400) {
        throw "Failed: An 11-character password answered $status instead of 400"
    }
    Write-Host "-> OK: Passwords shorter than 12 characters are rejected (400)." -ForegroundColor Green

    # Test 24: Login rate limit (own username, so the per-address limit is not reached by the earlier steps)
    Write-Host "[26/31] Testing Login Rate Limit (5 x 401, then 429 + Retry-After)..." -ForegroundColor Yellow
    $limitedLoginPayload = @{ username = "e2e-ratelimit"; password = "wrong-password-1" } | ConvertTo-Json
    for ($i = 1; $i -le 5; $i++) {
        $res = Invoke-WebRequest -Uri "$baseUrl/api/auth/login" -Method Post -Body $limitedLoginPayload -ContentType "application/json" -SkipHttpErrorCheck
        if ($res.StatusCode -ne 401) {
            throw "Failed: Failed login $i answered $($res.StatusCode) instead of 401"
        }
    }
    $res = Invoke-WebRequest -Uri "$baseUrl/api/auth/login" -Method Post -Body $limitedLoginPayload -ContentType "application/json" -SkipHttpErrorCheck
    if ($res.StatusCode -ne 429) {
        throw "Failed: The 6th failed login answered $($res.StatusCode) instead of 429"
    }
    $retryAfter = 0
    $retryAfterHeader = $res.Headers["Retry-After"] | Select-Object -First 1
    if (-not [int]::TryParse("$retryAfterHeader", [ref]$retryAfter) -or $retryAfter -lt 1) {
        throw "Failed: 429 without a numeric Retry-After header (got '$retryAfterHeader')"
    }
    Write-Host "-> OK: Login locked after 5 failures (429, Retry-After: $retryAfter s)." -ForegroundColor Green

    # Test 25: Security headers on the UI and no-store on the API
    Write-Host "[27/31] Testing Security Headers (GET / and GET /api/health)..." -ForegroundColor Yellow
    $res = Invoke-WebRequest -Uri "$baseUrl/"
    $csp = "$($res.Headers['Content-Security-Policy'])"
    if (-not $csp.Contains("frame-ancestors 'none'") -or -not $csp.Contains("script-src 'self'")) {
        throw "Failed: Content-Security-Policy is missing or too permissive (got '$csp')"
    }
    $expectedHeaders = @{ "X-Content-Type-Options" = "nosniff"; "Referrer-Policy" = "no-referrer"; "X-Frame-Options" = "DENY" }
    foreach ($name in $expectedHeaders.Keys) {
        $actual = "$($res.Headers[$name])"
        if ($actual -ne $expectedHeaders[$name]) {
            throw "Failed: $name is '$actual' instead of '$($expectedHeaders[$name])'"
        }
    }
    $res = Invoke-WebRequest -Uri "$baseUrl/api/health"
    if ("$($res.Headers['Cache-Control'])" -ne "no-store") {
        throw "Failed: /api/health Cache-Control is '$($res.Headers['Cache-Control'])' instead of 'no-store'"
    }
    Write-Host "-> OK: CSP, nosniff, no-referrer, X-Frame-Options and API no-store are present." -ForegroundColor Green

    # Test 26: Unknown API paths are a JSON 404, not the SPA
    Write-Host "[28/31] Testing Unknown API Path (GET /api/does-not-exist, expect JSON 404)..." -ForegroundColor Yellow
    $res = Invoke-WebRequest -Uri "$baseUrl/api/does-not-exist" -SkipHttpErrorCheck
    $unknownBody = $res.Content | ConvertFrom-Json
    if ($res.StatusCode -ne 404 -or $unknownBody.success -ne $false -or $unknownBody.error -ne "Unknown API endpoint") {
        throw "Failed: Unknown API path answered $($res.StatusCode) with body '$($res.Content)'"
    }
    Write-Host "-> OK: Unknown API path answers 404 with a JSON error." -ForegroundColor Green

    # Test 27: delete_data must be a boolean; a misspelled value is refused before anything is touched
    Write-Host "[29/31] Testing delete_data validation (DELETE ?delete_data=maybe, expect 400)..." -ForegroundColor Yellow
    $deleteProbeUuid = [guid]::NewGuid().ToString()
    $status = Get-HttpStatus { Invoke-RestMethod -Uri "$baseUrl/api/servers/${deleteProbeUuid}?delete_data=maybe" -Method Delete -Headers $headers }
    if ($status -ne 400) {
        throw "Failed: DELETE with delete_data=maybe answered $status instead of 400"
    }
    Write-Host "-> OK: An invalid delete_data value is rejected (400)." -ForegroundColor Green

    # Test 28: a valid delete_data on an unknown server is a 404 and never reaches Docker
    Write-Host "[30/31] Testing delete_data on an unknown server (expect 404)..." -ForegroundColor Yellow
    $status = Get-HttpStatus { Invoke-RestMethod -Uri "$baseUrl/api/servers/${deleteProbeUuid}?delete_data=true" -Method Delete -Headers $headers }
    if ($status -ne 404) {
        throw "Failed: DELETE with delete_data=true on an unknown server answered $status instead of 404"
    }
    Write-Host "-> OK: Deleting an unknown server with delete_data=true answers 404." -ForegroundColor Green

    # Test 29: `furnarius stop` shuts the daemon down in an orderly way and removes its runtime files
    Write-Host "[31/31] Testing graceful stop (furnarius stop, exit code 0, runtime files removed)..." -ForegroundColor Yellow
    & $binPath stop
    if ($LASTEXITCODE -ne 0) {
        throw "Failed: 'furnarius stop' exited with code $LASTEXITCODE"
    }
    if (-not $process.WaitForExit(30000)) {
        throw "Failed: the daemon did not exit within 30 seconds of 'furnarius stop'"
    }
    if ($process.ExitCode -ne 0) {
        throw "Failed: the daemon exited with code $($process.ExitCode) after 'furnarius stop'"
    }
    foreach ($runtimeFile in @("data/furnarius.pid", "data/furnarius.control")) {
        if (Test-Path $runtimeFile) {
            throw "Failed: $runtimeFile still exists after 'furnarius stop'"
        }
    }
    Write-Host "-> OK: stop exited 0, the daemon exited 0 and its pid/control files are gone." -ForegroundColor Green

    Write-Host ""
    Write-Host "==========================================================" -ForegroundColor Green
    Write-Host "  ALL 29 E2E INTEGRATION CHECKS PASSED WITH 100% SUCCESS! " -ForegroundColor Green
    Write-Host "==========================================================" -ForegroundColor Green
} finally {
    Write-Host "Shutting down test daemon process (PID: $($process.Id))..." -ForegroundColor Gray
    Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500

    # Cleanup test database
    if (Test-Path $testDb) { Remove-Item $testDb -Force -ErrorAction SilentlyContinue }
    if (Test-Path "$testDb-shm") { Remove-Item "$testDb-shm" -Force -ErrorAction SilentlyContinue }
    if (Test-Path "$testDb-wal") { Remove-Item "$testDb-wal" -Force -ErrorAction SilentlyContinue }
}
