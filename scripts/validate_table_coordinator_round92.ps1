# Runs ONLY the synthetic R92 coordinator regression suite.
# Deliberately does not invoke the R92 trainer or native evaluator.
param(
    [string]$PythonPath = "",
    [string]$LogPath = ""
)

$ErrorActionPreference = "Stop"
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
if (-not $PythonPath) {
    $PythonPath = Join-Path $root ".venv-gpu\Scripts\python.exe"
}
if (-not $LogPath) {
    $LogPath = Join-Path $root "target\round92\coordinator-suite-local.log"
}
# Resolve user-supplied relative paths before Push-Location changes cwd.
# Otherwise the preflight, redirection and final hash may target
# different files even though they use the same textual LogPath.
$LogPath = [System.IO.Path]::GetFullPath($LogPath)
if (-not [System.IO.Path]::IsPathRooted($PythonPath)) {
    $PythonPath = [System.IO.Path]::GetFullPath($PythonPath)
}
# Custom evidence paths are allowed only below the R92 target directory.
# Validate BEFORE creating parent directories or taking an output lock.
$evidenceRoot = [System.IO.Path]::GetFullPath((Join-Path $root "target\round92"))
$evidenceBoundary = [System.IO.Path]::GetFullPath((Join-Path $root "target"))
$evidencePrefix = $evidenceRoot.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
if (-not $LogPath.StartsWith($evidencePrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "R92 validation log must be inside the target/round92 evidence directory: $LogPath"
}

function Assert-NoR92ReparsePoint {
    param(
        [string]$Path,
        [string]$Boundary
    )

    $current = [System.IO.Path]::GetFullPath($Path)
    $boundaryPath = [System.IO.Path]::GetFullPath($Boundary)
    while ($current.StartsWith(
            $boundaryPath, [System.StringComparison]::OrdinalIgnoreCase)) {
        if (Test-Path -LiteralPath $current) {
            $item = Get-Item -LiteralPath $current -Force
            if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
                throw "R92 validation path cannot traverse a junction or symbolic link: $current"
            }
        }
        if ([string]::Equals(
                $current, $boundaryPath, [System.StringComparison]::OrdinalIgnoreCase)) {
            return
        }
        $parent = [System.IO.Directory]::GetParent($current)
        if ($null -eq $parent) {
            break
        }
        $current = $parent.FullName
    }
    throw "R92 validation path escaped its evidence boundary: $Path"
}

$test = Join-Path $root "scripts\test_table_coordinator_round92.py"
if (-not (Test-Path -LiteralPath $PythonPath -PathType Leaf)) {
    throw "R92 validation interpreter not found: $PythonPath"
}
if (-not (Test-Path -LiteralPath $test -PathType Leaf)) {
    throw "R92 coordinator regression suite not found: $test"
}

function Get-R92SourceHashes {
    param([string]$RepositoryRoot)

    $scripts = Join-Path $RepositoryRoot "scripts"
    $paths = @(Get-ChildItem -LiteralPath $scripts -Filter "v9_9_3_*.py" -File)
    $paths += Get-Item -LiteralPath (Join-Path $scripts "test_table_coordinator_round92.py")
    $paths += Get-Item -LiteralPath (Join-Path $scripts "test_table_training_round92.py")
    $paths += Get-Item -LiteralPath (Join-Path $scripts "validate_table_coordinator_round92.ps1")

    $hashes = [ordered]@{}
    foreach ($file in ($paths | Sort-Object FullName)) {
        $relative = $file.FullName.Substring($RepositoryRoot.Length).TrimStart('\', '/')
        $hashes[$relative.Replace('\', '/')] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    return $hashes
}

$logDirectory = Split-Path -Parent $LogPath
$manifest = Join-Path $logDirectory "coordinator-suite-local-result.json"
$lockPath = Join-Path $logDirectory "coordinator-suite-local.lock"
Assert-NoR92ReparsePoint -Path $logDirectory -Boundary $evidenceBoundary
Assert-NoR92ReparsePoint -Path $LogPath -Boundary $evidenceBoundary
Assert-NoR92ReparsePoint -Path $manifest -Boundary $evidenceBoundary
Assert-NoR92ReparsePoint -Path $lockPath -Boundary $evidenceBoundary
foreach ($reservedPath in @($manifest, $lockPath)) {
    $reservedFullPath = [System.IO.Path]::GetFullPath($reservedPath)
    if ([string]::Equals(
            $LogPath, $reservedFullPath, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "R92 validation log path collides with a reserved evidence file: $LogPath"
    }
}
New-Item -ItemType Directory -Path $logDirectory -Force | Out-Null
Assert-NoR92ReparsePoint -Path $logDirectory -Boundary $evidenceBoundary
Assert-NoR92ReparsePoint -Path $LogPath -Boundary $evidenceBoundary
Assert-NoR92ReparsePoint -Path $manifest -Boundary $evidenceBoundary
Assert-NoR92ReparsePoint -Path $lockPath -Boundary $evidenceBoundary
# The OS-held exclusive file handle is the lock, not the file's existence.
# OpenOrCreate allows a new run after a crash left the marker on disk;
# FileShare.None still rejects simultaneous validation processes.
$lock = [System.IO.File]::Open(
    $lockPath,
    [System.IO.FileMode]::OpenOrCreate,
    [System.IO.FileAccess]::Write,
    [System.IO.FileShare]::None
)
try {
    # A second attempt must never silently erase prior evidence.
    foreach ($artifact in @($LogPath, $manifest)) {
        if (Test-Path -LiteralPath $artifact) {
            throw "Existing R92 validation evidence must be preserved: $artifact"
        }
    }
    $sourceHashes = Get-R92SourceHashes -RepositoryRoot $root
    $sourceInventory = ConvertTo-Json -InputObject $sourceHashes -Compress -Depth 4
    $testSourceSha = $sourceHashes["scripts/test_table_coordinator_round92.py"]
    $pythonSourceSha = (Get-FileHash -LiteralPath $PythonPath -Algorithm SHA256).Hash.ToLowerInvariant()
    # Freeze the suite source before execution. The runner itself reports
    # unittest's actual discovered count, including inherited test methods.
    $testBytes = [System.IO.File]::ReadAllBytes($test)
    $testSha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $testSnapshotSha = [System.BitConverter]::ToString(
            $testSha256.ComputeHash($testBytes)
        ).Replace("-", "").ToLowerInvariant()
    }
    finally {
        $testSha256.Dispose()
    }
    if ($testSnapshotSha -cne $testSourceSha) {
        throw "R92 test source changed while its expected discovery count was being captured"
    }
    $startedAtUtc = [DateTime]::UtcNow.ToString("o")

    Push-Location $root
    try {
        # Windows PowerShell 5.1 can promote redirected native stderr into a
        # terminating error under Stop, hiding the native process exit code.
        $ErrorActionPreference = "Continue"
        $LASTEXITCODE = $null
        $launchError = $null
        $pythonExitCode = $null
        try {
            & $PythonPath -B $test *> $LogPath
            if ($null -eq $LASTEXITCODE) {
                $exitCode = 125
            }
            else {
                $pythonExitCode = [int]$LASTEXITCODE
                $exitCode = $pythonExitCode
            }
        }
        catch {
            # The preflight interpreter check is not atomic with invocation.
            # Preserve an already-created partial log, or create one if the
            # executable vanished before redirection could open it.
            $launchError = $_.Exception.Message
            $exitCode = 125
            Add-Content -LiteralPath $LogPath -Value ("Python launch failed: " + $launchError)
        }
    }
    finally {
        $ErrorActionPreference = "Stop"
        Pop-Location
    }

    # A deleted or inaccessible source must be a recorded failed validation,
    # not a terminating hashing exception that leaves no result manifest.
    $sourceUnchanged = $false
    $testSourceUnchanged = $false
    $sourceValidationError = $null
    try {
        $finalSourceHashes = Get-R92SourceHashes -RepositoryRoot $root
        $finalSourceInventory = ConvertTo-Json -InputObject $finalSourceHashes -Compress -Depth 4
        $sourceUnchanged = $finalSourceInventory -ceq $sourceInventory
        $testSourceUnchanged = (
            $finalSourceHashes["scripts/test_table_coordinator_round92.py"] -ceq $testSourceSha
        )
    }
    catch {
        $sourceValidationError = $_.Exception.Message
    }
    if (-not $sourceUnchanged -and $exitCode -eq 0) {
        $exitCode = 126
    }
    $pythonUnchanged = $false
    $pythonValidationError = $null
    $finalPythonSha = $null
    try {
        $finalPythonSha = (Get-FileHash -LiteralPath $PythonPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $pythonUnchanged = $finalPythonSha -ceq $pythonSourceSha
    }
    catch {
        $pythonValidationError = $_.Exception.Message
    }
    if (-not $pythonUnchanged -and $exitCode -eq 0) {
        $exitCode = 128
    }
    # A zero process exit alone cannot prove that unittest discovered or ran
    # anything. Require a positive test count and the final OK summary.
    $logValidationError = $null
    $logSha = $null
    $logText = ""
    try {
        # Decode and hash exactly the SAME byte snapshot. PowerShell 5.1
        # redirects native streams as UTF-16 with a BOM; StreamReader detects
        # that BOM while retaining compatibility with UTF-8 logs.
        $logBytes = [System.IO.File]::ReadAllBytes($LogPath)
        $sha256 = [System.Security.Cryptography.SHA256]::Create()
        try {
            $logSha = [System.BitConverter]::ToString(
                $sha256.ComputeHash($logBytes)
            ).Replace("-", "").ToLowerInvariant()
        }
        finally {
            $sha256.Dispose()
        }
        $memoryStream = [System.IO.MemoryStream]::new($logBytes, $false)
        $reader = [System.IO.StreamReader]::new(
            $memoryStream, [System.Text.Encoding]::UTF8, $true
        )
        try {
            $logText = $reader.ReadToEnd()
        }
        finally {
            $reader.Dispose()
        }
        if ((Get-FileHash -LiteralPath $LogPath -Algorithm SHA256).Hash.ToLowerInvariant() -cne $logSha) {
            throw "R92 validation log changed after its byte snapshot"
        }
    }
    catch {
        # Missing or unreadable log bytes must produce a failed manifest,
        # not an exception that discards the original Python exit evidence.
        $logValidationError = $_.Exception.Message
    }
    if ($null -eq $logText) {
        $logText = ""
    }
    $expectedMatches = [regex]::Matches($logText, '(?m)^\s*(?:python(?:\.exe)?\s*:\s*)?ALR_EXPECTED_TESTS=([0-9]+)\s*$')
    $expectedTests = 0
    if ($expectedMatches.Count -eq 1) {
        [int]::TryParse($expectedMatches[0].Groups[1].Value, [ref]$expectedTests) | Out-Null
    }
    $runMatches = [regex]::Matches($logText, '(?m)^\s*(?:python(?:\.exe)?\s*:\s*)?Ran ([0-9]+) tests? in ')
    $testCount = 0
    if ($runMatches.Count -eq 1) {
        # A malformed or oversized count is invalid evidence, not a reason
        # to abort before writing the failure manifest.
        [int]::TryParse($runMatches[0].Groups[1].Value, [ref]$testCount) | Out-Null
    }
    # Windows PowerShell 5.1 may prefix redirected native stderr lines
    # with the executable name; accept only that additional wrapper.
    $okLine = [regex]::IsMatch(
        $logText, '(?m)^\s*(?:python(?:\.exe)?\s*:\s*)?OK\s*$'
    )
    $unittestOk = (
        ($null -eq $logValidationError) -and
        ($expectedTests -gt 0) -and
        ($testCount -eq $expectedTests) -and $okLine
    )
    if (-not $unittestOk -and $exitCode -eq 0) {
        $exitCode = 127
    }
    $result = [ordered]@{
        schema = "ALR-R92-COORDINATOR-LOCAL-VALIDATION-1"
        command = @($PythonPath, "-B", $test)
        started_at_utc = $startedAtUtc
        completed_at_utc = [DateTime]::UtcNow.ToString("o")
        python_exit_code = $pythonExitCode
        python_launch_error = $launchError
        exit_code = $exitCode
        test_passed = ($exitCode -eq 0 -and $sourceUnchanged -and $unittestOk)
        tests_run = $testCount
        tests_expected = $expectedTests
        test_discovery_source_sha256 = $testSnapshotSha
        unittest_ok = $unittestOk
        log_validation_error = $logValidationError
        test_source_unchanged = $testSourceUnchanged
        source_inventory_unchanged = $sourceUnchanged
        source_validation_error = $sourceValidationError
        python_executable_sha256 = $pythonSourceSha
        python_executable_sha256_after = $finalPythonSha
        python_executable_unchanged = $pythonUnchanged
        python_validation_error = $pythonValidationError
        source_sha256 = $sourceHashes
        training_executed = $false
        log_path = $LogPath
        log_sha256 = $logSha
        test_source_sha256 = $testSourceSha
    }
    # Publish the result manifest atomically: a process interruption must
    # never leave a truncated JSON file under the official evidence name.
    $manifestTemp = $manifest + "." + [Guid]::NewGuid().ToString("N") + ".tmp"
    $manifestBytes = [System.Text.UTF8Encoding]::new($true).GetBytes(
        ($result | ConvertTo-Json -Depth 3)
    )
    $manifestStream = $null
    try {
        $manifestStream = [System.IO.File]::Open(
            $manifestTemp,
            [System.IO.FileMode]::CreateNew,
            [System.IO.FileAccess]::Write,
            [System.IO.FileShare]::None
        )
        $manifestStream.Write($manifestBytes, 0, $manifestBytes.Length)
        $manifestStream.Flush($true)
        $manifestStream.Dispose()
        $manifestStream = $null
        [System.IO.File]::Move($manifestTemp, $manifest)
    }
    finally {
        if ($null -ne $manifestStream) {
            $manifestStream.Dispose()
        }
        if (Test-Path -LiteralPath $manifestTemp) {
            Remove-Item -LiteralPath $manifestTemp -Force
        }
    }
    Write-Host "R92 coordinator test exit code: $exitCode"
    Write-Host "Log: $LogPath"
    Write-Host "Result: $manifest"
}
finally {
    $lock.Dispose()
}
exit $exitCode
