# Run the table-evidence regression gate from any working directory.
# This script is read-only with respect to source and never promotes a build.
param(
    [switch]$SkipClippy
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$logDir = Join-Path $root 'target\research-table-validation'
$summaryPath = Join-Path $logDir 'summary.txt'

New-Item -ItemType Directory -Path $logDir -Force | Out-Null
# The shared summary is the latest run's status. Hold an exclusive OS handle
# throughout validation so concurrent invocations cannot interleave updates.
# The file can remain on disk: the lock is the open handle, not its existence.
$lockPath = Join-Path $logDir 'validation.lock'
try {
    $lock = [System.IO.File]::Open(
        $lockPath,
        [System.IO.FileMode]::OpenOrCreate,
        [System.IO.FileAccess]::ReadWrite,
        [System.IO.FileShare]::None
    )
} catch [System.IO.IOException] {
    throw 'Another table validation is running. The summary was not modified.'
}
try {
$runId = '{0}-{1}' -f [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssfffffffZ'), $PID
$runLogDir = Join-Path $logDir $runId
New-Item -ItemType Directory -Path $runLogDir -Force | Out-Null

# The test and Clippy gates compile the crate in its workspace context.
# Fingerprint workspace Rust sources, manifests, formatting configuration and
# this verifier. Ignore generated build outputs under target.
function Get-WorkspaceFingerprint {
    param([string]$ManifestPath)
    $inputs = @(
        Get-ChildItem -LiteralPath (Join-Path $root 'crates') -Recurse -File |
            Where-Object { $_.Extension -eq '.rs' -or $_.Name -eq 'Cargo.toml' }
    )
    foreach ($name in @(
        'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'rust-toolchain',
        'rustfmt.toml', '.rustfmt.toml', '.cargo\config.toml', '.cargo\config',
        'scripts\verify_research_table_cells.ps1'
    )) {
        $path = Join-Path $root $name
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            $inputs += Get-Item -LiteralPath $path
        }
    }
    $lines = @(
        $inputs | Sort-Object -Property FullName | ForEach-Object {
            '{0}:{1}' -f $_.FullName.Substring($root.Length), (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash
        }
    )
    if ($ManifestPath) {
        $lines | Set-Content -LiteralPath $ManifestPath -Encoding UTF8
    }
    $bytes = [System.Text.Encoding]::UTF8.GetBytes(($lines -join "`n"))
    $hasher = [System.Security.Cryptography.SHA256]::Create()
    try {
        $digest = $hasher.ComputeHash($bytes)
        return ([System.BitConverter]::ToString($digest)).Replace('-', '')
    } finally {
        $hasher.Dispose()
    }
}

$results = New-Object System.Collections.Generic.List[string]
$sourceManifest = Join-Path $runLogDir 'source-manifest.txt'
$sourceHash = Get-WorkspaceFingerprint -ManifestPath $sourceManifest
$results.Add("workspace_source_sha256: $sourceHash")
$results.Add('status: IN_PROGRESS')
$results.Add("source_manifest: $sourceManifest")
$results.Add("run_id: $runId")
$results.Add("logs: $runLogDir")
$results | Set-Content -LiteralPath $summaryPath -Encoding UTF8

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $results.Add('prerequisites: FAIL (Cargo is not available on PATH)')
    $results[1] = 'status: FAIL'
    $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
    throw 'Cargo is not available on PATH.'
}

function Invoke-Gate {
    param(
        [string]$Name,
        [string[]]$Arguments
    )

    $logPath = Join-Path $runLogDir ($Name + '.log')
    Write-Host ("Running {0}: cargo {1}" -f $Name, ($Arguments -join ' '))
    # PowerShell 5.1 can classify a native tool's stderr as an error record.
    # The process exit code, not stderr formatting, decides the gate result.
    $previousPreference = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & cargo @Arguments *> $logPath
        $exitCode = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previousPreference
    }
    $currentManifest = Join-Path $runLogDir ($Name + '-source-manifest.txt')
    $currentHash = Get-WorkspaceFingerprint -ManifestPath $currentManifest
    if ($currentHash -ne $sourceHash) {
        $differencePath = Join-Path $runLogDir ($Name + '-source-diff.txt')
        Compare-Object (Get-Content -LiteralPath $sourceManifest) (Get-Content -LiteralPath $currentManifest) |
            Out-String | Set-Content -LiteralPath $differencePath -Encoding UTF8
        $results.Add('source_stability: FAIL (workspace sources changed during validation)')
        $results.Add("source_diff: $differencePath")
        $results[1] = 'status: FAIL'
        $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
        throw 'Workspace sources changed during validation; results cannot be attributed to one snapshot.'
    }
    if ($exitCode -ne 0) {
        $results.Add(("{0}: FAIL (exit {1})" -f $Name, $exitCode))
        $results[1] = 'status: FAIL'
        $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
        Get-Content -LiteralPath $logPath -Tail 40
        throw ("Validation stopped at {0}. Full output: {1}" -f $Name, $logPath)
    }
    $results.Add(("{0}: PASS" -f $Name))
    $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
}

Push-Location -LiteralPath $root
try {
    Invoke-Gate -Name 'table-tests' -Arguments @(
        'test', '-p', 'alr-models', '--features',
        'research-diagnostics', 'research_table_cells', '--locked'
    )
    Invoke-Gate -Name 'format-check' -Arguments @('fmt', '--all', '--', '--check')
    if (-not $SkipClippy) {
        Invoke-Gate -Name 'clippy' -Arguments @(
            'clippy', '-p', 'alr-models', '--features',
            'research-diagnostics', '--all-targets', '--locked',
            '--', '-D', 'warnings'
        )
    } else {
        $results.Add('clippy: SKIPPED (validation is incomplete)')
        $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
    }
    $finalManifest = Join-Path $runLogDir 'final-source-manifest.txt'
    $finalHash = Get-WorkspaceFingerprint -ManifestPath $finalManifest
    if ($finalHash -ne $sourceHash) {
        $differencePath = Join-Path $runLogDir 'final-source-diff.txt'
        Compare-Object (Get-Content -LiteralPath $sourceManifest) (Get-Content -LiteralPath $finalManifest) |
            Out-String | Set-Content -LiteralPath $differencePath -Encoding UTF8
        $results.Add("source_diff: $differencePath")
        throw 'Workspace sources changed during validation; results cannot be attributed to one snapshot.'
    }
    $results.Add('source_stability: PASS')
    $results[1] = if ($SkipClippy) { 'status: PARTIAL' } else { 'status: PASS' }
    $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
    Get-Content -LiteralPath $summaryPath
} catch {
    $failure = $_.Exception.Message
    $hasFailureDetail = @($results | Where-Object {
        $_ -match '^(?!status:)[a-z-]+: FAIL'
    }).Count -gt 0
    $results[1] = 'status: FAIL'
    if (-not $hasFailureDetail) {
        $results.Add(('execution: FAIL ({0})' -f $failure))
    }
    $results | Set-Content -LiteralPath $summaryPath -Encoding UTF8
    throw
} finally {
    Pop-Location
}
} finally {
    try {
        # A run-local summary survives subsequent validations and can be
        # matched unambiguously to its own logs and source manifest.
        if ($runLogDir -and (Test-Path -LiteralPath $summaryPath -PathType Leaf)) {
            Copy-Item -LiteralPath $summaryPath -Destination (Join-Path $runLogDir 'summary.txt') -Force
        }
    } finally {
        $lock.Dispose()
    }
}
