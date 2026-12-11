# Removes only regenerable Cargo compilation artifacts.
# Defaults to a dry run. -PruneBuildOutputs additionally removes Cargo's
# generated build, deps, examples and fingerprint caches from standard profiles.
# Never touches models, datasets, experiment captures, source files, evidence,
# or whole target profiles. Optional debug-only mode keeps active release
# services and the entire release/research profiles untouched.
param([switch]$Apply, [switch]$PruneBuildOutputs, [switch]$DebugOnlyWithReleaseRuntime)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (-not (Test-Path -LiteralPath (Join-Path $root '.git') -PathType Container)) {
    throw 'Repository root not recognized.'
}
if (-not (Test-Path -LiteralPath (Join-Path $root 'AGENTS.md') -PathType Leaf)) {
    throw 'ALR repository marker missing.'
}

$caches = @(
    'target\debug\incremental',
    'target\release\incremental',
    'target\research\incremental'
)
if ($PruneBuildOutputs) {
    foreach ($profile in @('debug', 'release', 'research')) {
        foreach ($subdir in @('deps', 'examples', 'build', '.fingerprint')) {
            $caches += ('target\' + $profile + '\' + $subdir)
        }
    }
}
if ($DebugOnlyWithReleaseRuntime) {
    $caches = @($caches | Where-Object { $_ -like 'target\debug\*' })
}
$runningNames = @('cargo', 'rustc', 'rustdoc', 'clippy-driver', 'link', 'lld-link',
                  'alr', 'alr-serve', 'native-table')

function Assert-SafeCleanupProcessState {
    $active = @(Get-Process -Name $runningNames -ErrorAction SilentlyContinue)
    if ($active.Count -eq 0) {
        return
    }
    if (-not $DebugOnlyWithReleaseRuntime) {
        $active | Select-Object ProcessName, Id | Format-Table
        throw 'Cargo/Rust/link process active; cleanup refused.'
    }

    # Never clean alongside a build, debugger/linker or a non-release runtime.
    # A release-only server cannot be affected by deleting debug artifacts,
    # provided its loaded modules and command-line paths stay outside debug.
    $releasePrefix = (Join-Path $root 'target\release') + [IO.Path]::DirectorySeparatorChar
    $debugPrefix = (Join-Path $root 'target\debug') + [IO.Path]::DirectorySeparatorChar
    foreach ($proc in $active) {
        if ($proc.ProcessName -notin @('alr', 'alr-serve', 'native-table')) {
            throw ('Build process active; cleanup refused: ' + $proc.ProcessName + '#' + $proc.Id)
        }
        $exe = try { [IO.Path]::GetFullPath($proc.Path) } catch {
            throw ('Cannot inspect runtime executable; cleanup refused: ' + $proc.Id)
        }
        if (-not $exe.StartsWith($releasePrefix, [StringComparison]::OrdinalIgnoreCase)) {
            throw ('Runtime is not isolated to release; cleanup refused: ' + $exe)
        }
        try {
            $modules = @($proc.Modules)
        } catch {
            throw ('Cannot inspect runtime modules; cleanup refused: ' + $proc.Id)
        }
        foreach ($module in $modules) {
            if ($module.FileName.StartsWith($debugPrefix, [StringComparison]::OrdinalIgnoreCase)) {
                throw ('Runtime loads a debug module; cleanup refused: ' + $module.FileName)
            }
        }
        $metadata = Get-CimInstance Win32_Process -Filter ('ProcessId = ' + $proc.Id)
        if ($null -eq $metadata -or [string]::IsNullOrWhiteSpace($metadata.CommandLine)) {
            throw ('Cannot inspect runtime command line; cleanup refused: ' + $proc.Id)
        }
        if ($metadata.CommandLine.IndexOf($debugPrefix, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw ('Runtime references debug profile in command line; cleanup refused: ' + $proc.Id)
        }
    }
}

if ($Apply -or $DebugOnlyWithReleaseRuntime) {
    Assert-SafeCleanupProcessState
}

$beforeFree = (Get-PSDrive -Name ([IO.Path]::GetPathRoot($root).Substring(0, 1))).Free
$removed = New-Object System.Collections.Generic.List[string]
$validated = New-Object System.Collections.Generic.List[string]
foreach ($relative in $caches) {
    $expected = Join-Path $root $relative
    if (-not (Test-Path -LiteralPath $expected -PathType Container)) {
        continue
    }
    $actual = (Resolve-Path -LiteralPath $expected).Path
    if ($actual -ne $expected) {
        throw ('Unexpected cache path: ' + $actual)
    }
    if ((Get-Item -LiteralPath $actual).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw ('Refusing reparse point: ' + $actual)
    }
    $nestedReparse = Get-ChildItem -LiteralPath $actual -Recurse -Force -Attributes ReparsePoint -ErrorAction Stop |
        Select-Object -First 1
    if ($null -ne $nestedReparse) {
        throw ('Refusing cache containing a reparse point: ' + $nestedReparse.FullName)
    }
    & git -C $root check-ignore -q -- ($relative.Replace([IO.Path]::DirectorySeparatorChar, '/'))
    if ($LASTEXITCODE -ne 0) {
        throw ('Cache path is not git-ignored: ' + $relative)
    }
    $validated.Add($actual)
}
if (-not $Apply) {
    foreach ($path in $validated) {
        Write-Output ('DRY RUN: ' + $path)
    }
} else {
    foreach ($actual in $validated) {
        Assert-SafeCleanupProcessState
        Remove-Item -LiteralPath $actual -Recurse -Force
        if (Test-Path -LiteralPath $actual) {
            throw ('Cache directory still exists after removal: ' + $actual)
        }
        $removed.Add($actual)
        Write-Output ('REMOVED: ' + $actual)
    }
}

$afterFree = (Get-PSDrive -Name ([IO.Path]::GetPathRoot($root).Substring(0, 1))).Free
Write-Output ('root: ' + $root)
Write-Output ('mode: ' + $(if ($Apply) { 'apply' } else { 'dry-run' }))
Write-Output ('prune_build_outputs: ' + [bool]$PruneBuildOutputs)
Write-Output ('debug_only_with_release_runtime: ' + [bool]$DebugOnlyWithReleaseRuntime)
Write-Output ('directories_selected: ' + $validated.Count)
Write-Output ('directories_removed: ' + $removed.Count)
Write-Output ('free_bytes_before: ' + $beforeFree)
Write-Output ('free_bytes_after: ' + $afterFree)
Write-Output ('free_bytes_delta: ' + ($afterFree - $beforeFree))
