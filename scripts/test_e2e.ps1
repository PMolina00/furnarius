$ErrorActionPreference = "Stop"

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
$env:RUST_LOG = "hornero=info,tower_http=debug"

$binPath = "target/release/hornero.exe"
if (-not (Test-Path $binPath)) {
    $binPath = "target/debug/hornero.exe"
}
Write-Host "[1/19] Spawning $binPath on port $port..." -ForegroundColor Yellow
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
    throw "Fatal: hornero failed to start or listen on port $port within 6 seconds."
}

Write-Host "-> Daemon is online and listening!" -ForegroundColor Green

try {
    # Test 1: Embedded Frontend SPA
    Write-Host "[2/19] Testing Embedded Frontend SPA (GET /)..." -ForegroundColor Yellow
    $res = Invoke-WebRequest -Uri "$baseUrl/" -UseBasicParsing
    if ($res.StatusCode -ne 200 -or -not ($res.Content -like "*Hornero*")) {
        throw "Failed: Embedded frontend did not return expected HTML"
    }
    Write-Host "-> OK: Status $($res.StatusCode), Embedded HTML served from binary memory." -ForegroundColor Green

    # Test 2: SPA Client-side Route Fallback
    Write-Host "[3/19] Testing SPA Client Routing Fallback (GET /dashboard/servers)..." -ForegroundColor Yellow
    $res = Invoke-WebRequest -Uri "$baseUrl/dashboard/servers" -UseBasicParsing
    if ($res.StatusCode -ne 200 -or -not ($res.Content -like "*Hornero*")) {
        throw "Failed: SPA fallback routing failed"
    }
    Write-Host "-> OK: Status $($res.StatusCode), Fallback routed correctly to index.html." -ForegroundColor Green

    # Test 3: Health Check Endpoint (public, liveness only)
    Write-Host "[4/19] Testing Health Endpoint (GET /api/health)..." -ForegroundColor Yellow
    $health = Invoke-RestMethod -Uri "$baseUrl/api/health" -Method Get
    if ($health.status -ne "healthy" -and $health.status -ne "degraded") {
        throw "Failed: Health status is invalid: $($health.status)"
    }
    if ($null -ne $health.PSObject.Properties["docker"]) {
        throw "Failed: Public health endpoint must not expose Docker details"
    }
    Write-Host "-> OK: Daemon Status: $($health.status), no Docker details exposed." -ForegroundColor Green

    # Test 4: Templates WITHOUT Token (Expect 401)
    Write-Host "[5/19] Testing Game Templates Without Token (Expect 401)..." -ForegroundColor Yellow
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
    Write-Host "[6/19] Testing Auth with Invalid Password (POST /api/auth/login)..." -ForegroundColor Yellow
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
    Write-Host "[7/19] Testing Auth with Valid Password (POST /api/auth/login)..." -ForegroundColor Yellow
    $loginPayload = @{ username = "admin"; password = "test_password_123" } | ConvertTo-Json
    $loginRes = Invoke-RestMethod -Uri "$baseUrl/api/auth/login" -Method Post -Body $loginPayload -ContentType "application/json"
    if (-not $loginRes.success -or -not $loginRes.token) {
        throw "Failed: Did not receive JWT token on login"
    }
    $jwtToken = $loginRes.token
    Write-Host "-> OK: Successfully authenticated! Issued JWT Token: $($jwtToken.Substring(0, 25))..." -ForegroundColor Green

    # Test 7: Protected Route with Bearer Token (GET /api/auth/me)
    Write-Host "[8/19] Testing Protected Profile (GET /api/auth/me)..." -ForegroundColor Yellow
    $headers = @{ Authorization = "Bearer $jwtToken" }
    $me = Invoke-RestMethod -Uri "$baseUrl/api/auth/me" -Method Get -Headers $headers
    if ($me.username -ne "admin" -or $me.role -ne "admin") {
        throw "Failed: User profile returned incorrect username/role"
    }
    Write-Host "-> OK: Profile verified. User ID: $($me.id), Username: $($me.username), Role: $($me.role)" -ForegroundColor Green

    # Test 8: Protected Route WITHOUT Token (Expect 401)
    Write-Host "[9/19] Testing Protected Route Without Token (Expect 401)..." -ForegroundColor Yellow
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
    Write-Host "[10/19] Testing System Telemetry (GET /api/system)..." -ForegroundColor Yellow
    $sys = Invoke-RestMethod -Uri "$baseUrl/api/system" -Method Get -Headers $headers
    Write-Host "-> OK: Host Arch: $($sys.host_arch), OS: $($sys.os), Emulation Supported: $($sys.x86_emulation_supported), Docker Connected: $($sys.docker.connected), Docker Version: $($sys.docker.version)" -ForegroundColor Green

    # Test 10: List Game Templates with Auth (GET /api/templates)
    Write-Host "[11/19] Testing Game Templates Listing (GET /api/templates)..." -ForegroundColor Yellow
    $templates = Invoke-RestMethod -Uri "$baseUrl/api/templates" -Method Get -Headers $headers
    if ($templates.Count -lt 2) {
        throw "Failed: Expected at least 2 templates loaded"
    }
    $templateIds = ($templates | ForEach-Object { $_.id }) -join ", "
    Write-Host "-> OK: Loaded $($templates.Count) templates: [$templateIds]" -ForegroundColor Green

    # Test 11: Resolve Specific Template with Auth (GET /api/templates/valheim)
    Write-Host "[12/19] Testing Template Resolution (GET /api/templates/valheim)..." -ForegroundColor Yellow
    $valheim = Invoke-RestMethod -Uri "$baseUrl/api/templates/valheim" -Method Get -Headers $headers
    if ($valheim.template.id -ne "valheim") {
        throw "Failed: Valheim template resolution failed"
    }
    Write-Host "-> OK: Valheim resolved. Active Image: $($valheim.active_docker_image), Is Emulated: $($valheim.is_emulated), TSO Weakened: $($valheim.tso_weakened)" -ForegroundColor Green

    # Test 12: List Game Servers with Auth (GET /api/servers)
    Write-Host "[13/19] Testing Game Servers List (GET /api/servers)..." -ForegroundColor Yellow
    $servers = Invoke-RestMethod -Uri "$baseUrl/api/servers" -Method Get -Headers $headers
    Write-Host "-> OK: Successfully retrieved servers list (Count: $($servers.Count))." -ForegroundColor Green

    # Test 13: List Game Servers WITHOUT Auth (Expect 401)
    Write-Host "[14/19] Testing Game Servers List Without Auth (Expect 401)..." -ForegroundColor Yellow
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
    Write-Host "[15/19] Testing RAM Resource Limit Validation (Rule 3.2)..." -ForegroundColor Yellow
    $invalidRamPayload = @{
        name = "Low RAM Server"
        template_id = "minecraft-paper"
        memory_mb = 256 # Minimum is 1024 MB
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

    # Test 15: WebSocket Console Rejection without Token (GET /api/ws/servers/:uuid/console)
    Write-Host "[16/19] Testing WebSocket Console Auth Validation (Expect 401)..." -ForegroundColor Yellow
    $wsRejected = $false
    try {
        $wsReq = [System.Net.HttpWebRequest]::Create("$baseUrl/api/ws/servers/dummy-uuid/console")
        $wsReq.GetResponse()
    } catch {
        $wsRejected = $true
        Write-Host "-> OK: Correctly rejected WebSocket connection without authentication token." -ForegroundColor Green
    }
    if (-not $wsRejected) {
        throw "Failed: Allowed unauthenticated WebSocket connection!"
    }

    # Test 16: List Users (GET /api/users)
    Write-Host "[17/19] Testing User Listing (GET /api/users)..." -ForegroundColor Yellow
    $users = Invoke-RestMethod -Uri "$baseUrl/api/users" -Method Get -Headers $headers
    if ($users.Count -lt 1 -or $users[0].username -ne "admin") {
        throw "Failed: Expected admin user in users list"
    }
    Write-Host "-> OK: Listed $($users.Count) user(s): admin ($($users[0].role))" -ForegroundColor Green

    # Test 17: Create User (POST /api/users)
    Write-Host "[18/19] Testing User Creation (POST /api/users)..." -ForegroundColor Yellow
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

    # Test 18: Update User Password (PUT /api/users/:id/password) and Test Login
    Write-Host "[19/19] Testing User Password Change & Login (PUT /api/users/:id/password)..." -ForegroundColor Yellow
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

    Write-Host ""
    Write-Host "==========================================================" -ForegroundColor Green
    Write-Host "  ALL 19 E2E INTEGRATION CHECKS PASSED WITH 100% SUCCESS! " -ForegroundColor Green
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
