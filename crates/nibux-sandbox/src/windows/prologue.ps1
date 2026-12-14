# Run before every command NBX Code starts in its Windows sandbox (an AppContainer): dot-sourced from the private
# directory by the command line the driver builds (windows/shell.rs). Each part is here because Windows PowerShell
# 5.1 was seen without it in the container, on both Windows runners of the CI.

# Progress records are off: with its outputs piped, PowerShell writes them on standard error.
$ProgressPreference = 'SilentlyContinue'

# A Microsoft Store app alias on the PATH (python.exe, py.exe... in %LOCALAPPDATA%\Microsoft\WindowsApps) leads to
# a program under C:\Program Files\WindowsApps, which no command here can start, in a folder the container cannot even
# list: NBX Code names those aliases in NIBUX_STORE_ALIASES (read outside the container), and a name not found that
# is one of them is refused with the reason and the way out instead of "not recognized".
if ($env:NIBUX_STORE_ALIASES) {
    $ExecutionContext.InvokeCommand.CommandNotFoundAction = {
        param($Name, $LookupArgs)
        $bare = ($Name -replace '\.exe$', '').ToLowerInvariant()
        if (($env:NIBUX_STORE_ALIASES -split ';') -contains $bare) {
            $LookupArgs.StopSearch = $true
            $said = $bare.Replace("'", "''")                # a name read from a folder: quoted as PowerShell text
            $LookupArgs.CommandScriptBlock = [ScriptBlock]::Create(
                "throw '$said is a Microsoft Store app alias (%LOCALAPPDATA%\Microsoft\WindowsApps): the program it leads to, under C:\Program Files\WindowsApps, is given only to its own package, and a sandboxed command cannot start it. Install it for all users (Python from python.org: Install for all users, in C:\Program Files), or for yourself and open its folder: --read %LOCALAPPDATA%\Programs\Python'")
        }
    }
}

# The module path is the system's own modules, and the two that hold the everyday commands (Get-Content,
# Write-Output...) are loaded: with the path Windows composes, PowerShell finds none of its commands there.
$env:PSModulePath = "$PSHOME\Modules"
Import-Module Microsoft.PowerShell.Management, Microsoft.PowerShell.Utility

# The project is a drive of its own, Project:, and the starting location. The container cannot look at C:\ nor at
# C:\Users, and PowerShell's file system provider looks at every folder from the root of the drive down before it
# takes a location: from the root of Project: it looks at the project only.
$null = New-PSDrive -Name Project -PSProvider FileSystem -Root ([Environment]::CurrentDirectory) -Scope Global

# Set-Location takes the project's real path too (a caller that knows the project as C:\... can go there): a path
# at or beneath the project's is turned into its Project: form, then given to the real command.
function global:Set-Location {
    [CmdletBinding(DefaultParameterSetName = 'Path')]
    param(
        [Parameter(ParameterSetName = 'Path', Position = 0, ValueFromPipeline = $true, ValueFromPipelineByPropertyName = $true)][string]$Path,
        [Parameter(ParameterSetName = 'LiteralPath', Mandatory = $true, ValueFromPipelineByPropertyName = $true)][Alias('PSPath')][string]$LiteralPath,
        [switch]$PassThru,
        [Parameter(ParameterSetName = 'Stack', ValueFromPipelineByPropertyName = $true)][string]$StackName)
    process {
        $root = (Get-PSDrive Project).Root.TrimEnd('\')
        foreach ($name in 'Path', 'LiteralPath') {
            $given = $PSBoundParameters[$name]
            if ($given -and ($given -eq $root -or $given.StartsWith("$root\", [StringComparison]::OrdinalIgnoreCase))) {
                $PSBoundParameters[$name] = 'Project:\' + $given.Substring($root.Length).TrimStart('\')
            }
        }
        Microsoft.PowerShell.Management\Set-Location @PSBoundParameters
    }
}

# Remove-Item, Rename-Item and Move-Item first ask whether the item is the current location or above it, and for
# an item on the current drive that question looks at every folder from C:\ down: refused in the container. So the
# three are given the item by its real path (a Project: path and a relative one are turned into it), which is on
# another drive than the current location, and the question is not asked.
function global:ConvertTo-NibuxRealPath([string]$Given, [bool]$Literal) {
    if (-not $Given) { return $Given }
    if ($Given -like 'Project:*') {
        $prefix = (Get-PSDrive Project).Root.TrimEnd('\')
        $rest = $Given.Substring(8).TrimStart('\', '/')
    } elseif ($Given -match '^([\\/]|[^\\/:]+:)' -or $Given.Contains('::') -or (Get-Location).Provider.Name -ne 'FileSystem') {
        return $Given                                   # rooted, on a drive, named with its provider, or not a file: as it is
    } else {
        $prefix = (Get-Location).ProviderPath.TrimEnd('\')
        $rest = $Given
    }
    if (-not $Literal) { $prefix = [WildcardPattern]::Escape($prefix) }
    if ($rest) { "$prefix\$rest" } else { $prefix }
}

function global:Set-NibuxRealPaths($Bound) {
    foreach ($name in 'Path', 'LiteralPath', 'Destination') {
        if (-not $Bound.ContainsKey($name)) { continue }
        $value = $Bound[$name]
        if ($value -is [array]) {
            $Bound[$name] = @(foreach ($one in $value) { ConvertTo-NibuxRealPath $one ($name -ne 'Path') })
        } else {
            $Bound[$name] = ConvertTo-NibuxRealPath $value ($name -ne 'Path')
        }
    }
}

function global:Remove-Item {
    [CmdletBinding(DefaultParameterSetName = 'Path', SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(ParameterSetName = 'Path', Mandatory = $true, Position = 0, ValueFromPipeline = $true, ValueFromPipelineByPropertyName = $true)][string[]]$Path,
        [Parameter(ParameterSetName = 'LiteralPath', Mandatory = $true, ValueFromPipelineByPropertyName = $true)][Alias('PSPath')][string[]]$LiteralPath,
        [string]$Filter, [string[]]$Include, [string[]]$Exclude, [switch]$Recurse, [switch]$Force, [string[]]$Stream)
    process {
        Set-NibuxRealPaths $PSBoundParameters
        Microsoft.PowerShell.Management\Remove-Item @PSBoundParameters
    }
}

function global:Rename-Item {
    [CmdletBinding(DefaultParameterSetName = 'ByPath', SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(ParameterSetName = 'ByPath', Mandatory = $true, Position = 0, ValueFromPipeline = $true, ValueFromPipelineByPropertyName = $true)][string]$Path,
        [Parameter(ParameterSetName = 'ByLiteralPath', Mandatory = $true, ValueFromPipelineByPropertyName = $true)][Alias('PSPath')][string]$LiteralPath,
        [Parameter(Mandatory = $true, Position = 1, ValueFromPipelineByPropertyName = $true)][string]$NewName,
        [switch]$Force, [switch]$PassThru)
    process {
        Set-NibuxRealPaths $PSBoundParameters
        Microsoft.PowerShell.Management\Rename-Item @PSBoundParameters
    }
}

function global:Move-Item {
    [CmdletBinding(DefaultParameterSetName = 'Path', SupportsShouldProcess = $true, ConfirmImpact = 'Medium')]
    param(
        [Parameter(ParameterSetName = 'Path', Mandatory = $true, Position = 0, ValueFromPipeline = $true, ValueFromPipelineByPropertyName = $true)][string[]]$Path,
        [Parameter(ParameterSetName = 'LiteralPath', Mandatory = $true, ValueFromPipelineByPropertyName = $true)][Alias('PSPath')][string[]]$LiteralPath,
        [Parameter(Position = 1, ValueFromPipelineByPropertyName = $true)][string]$Destination,
        [switch]$Force, [string]$Filter, [string[]]$Include, [string[]]$Exclude, [switch]$PassThru)
    process {
        Set-NibuxRealPaths $PSBoundParameters
        Microsoft.PowerShell.Management\Move-Item @PSBoundParameters
    }
}

Set-Location -LiteralPath 'Project:\'

# The console's input and output are UTF-8 whatever the machine's code page, and so is what is piped to a program.
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = [Console]::OutputEncoding
$OutputEncoding = [Console]::OutputEncoding
