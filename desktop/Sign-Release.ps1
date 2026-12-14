#requires -Version 7.2
# Private build tool. Run -Initialize once as the release owner. Keep this
# script outside the delivery directory. Only the public key goes in VIVI.
using namespace System.IO
using namespace System.IO.Compression
using namespace System.Security.Cryptography
using namespace System.Management.Automation.Language

[CmdletBinding(DefaultParameterSetName='Release',PositionalBinding=$false)]
param(
    [Parameter(Mandatory,ParameterSetName='Initialize')][switch]$Initialize,
    [Parameter(Mandatory,ParameterSetName='Release')][ValidatePattern('^(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\z')][string]$Version,
    [Parameter(Mandatory,ParameterSetName='Release')][ValidateNotNullOrEmpty()][string]$Folder,
    [Parameter(Mandatory,ParameterSetName='Release')][ValidateNotNullOrEmpty()][string]$Output
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'This tool requires Windows CNG.' }

function Open-ViviSigningKey([bool]$Create) {
    $name = 'VIVI-o7-stable-v1'
    $provider = [CngProvider]::MicrosoftSoftwareKeyStorageProvider
    if ([CngKey]::Exists($name,$provider,[CngKeyOpenOptions]::None)) {
        $key = [CngKey]::Open($name,$provider,[CngKeyOpenOptions]::None)
    } else {
        if (!$Create) { throw 'Signing key missing. Release mode never creates or replaces keys.' }
        $options = [CngKeyCreationParameters]::new()
        $options.Provider = $provider
        $options.KeyCreationOptions = [CngKeyCreationOptions]::None
        $options.ExportPolicy = [CngExportPolicies]::None
        $options.KeyUsage = [CngKeyUsages]::Signing
        $options.Parameters.Add([CngProperty]::new('Length',[BitConverter]::GetBytes([int]3072),[CngPropertyOptions]::None))
        $key = [CngKey]::Create([CngAlgorithm]::Rsa,$name,$options)
    }
    if ($key.IsMachineKey -or $key.IsEphemeral -or $key.KeyName -cne $name -or
        $key.Provider.Provider -cne $provider.Provider -or $key.AlgorithmGroup -ne [CngAlgorithmGroup]::Rsa -or
        $key.KeySize -ne 3072 -or $key.ExportPolicy -ne [CngExportPolicies]::None -or
        $key.KeyUsage -ne [CngKeyUsages]::Signing) {
        $key.Dispose()
        throw 'The existing key does not meet the VIVI signing policy. No key was replaced.'
    }
    return $key
}

function Get-ViviLocalDirectory([string]$InputPath,[bool]$AllowNewLeaf) {
    $full = [Path]::TrimEndingDirectorySeparator($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InputPath))
    if ($full -notmatch '^[A-Za-z]:\\[^:]+$' -or
        [DriveInfo]::new([Path]::GetPathRoot($full)).DriveType -notin 'Fixed','Removable','Ram') {
        throw 'Choose a local directory below the drive root.'
    }
    $node = [Path]::GetPathRoot($full)
    foreach ($part in $full.Substring($node.Length).Split('\')) {
        if ($part -match '[. ]$') { throw "Ambiguous directory name in $full" }
        $node = [Path]::Combine($node,$part)
        if ($AllowNewLeaf -and $node -ceq $full -and !(Test-Path -LiteralPath $node)) { break }
        $item = Get-Item -LiteralPath $node -Force
        if (!$item.PSIsContainer -or ($item.Attributes -band [FileAttributes]::ReparsePoint) -or $item.LinkType) {
            throw "Linked or invalid directory $node"
        }
    }
    return $full
}

function Read-ViviText([FileStream]$Stream) {
    $reader = [StreamReader]::new($Stream,[Text.UTF8Encoding]::new($false,$true),$true,4096,$true)
    try { return $reader.ReadToEnd() }
    finally { $reader.Dispose(); $Stream.Position = 0 }
}

function Get-ViviSha256([FileStream]$Stream) {
    $hash = [SHA256]::Create()
    try { return [Convert]::ToHexString($hash.ComputeHash($Stream)) }
    finally { $hash.Dispose(); $Stream.Position = 0 }
}

function Get-ViviRuntimeBinding([string]$Source) {
    $tokens = $errors = $null
    $ast = [Parser]::ParseInput($Source,[ref]$tokens,[ref]$errors)
    if ($errors.Count) { throw 'Launcher script parse error.' }
    $assignments = @($ast.FindAll({
        param($n)
        $n -is [AssignmentStatementAst] -and $n.Left -is [VariableExpressionAst] -and
            $n.Left.VariablePath.UserPath -eq 'runtimeHash'
    },$true))
    if ($assignments.Count -ne 1 -or $assignments[0].Operator -ne [TokenKind]::Equals -or
        $assignments[0].Right -isnot [CommandExpressionAst] -or
        $assignments[0].Right.Expression -isnot [StringConstantExpressionAst] -or
        $assignments[0].Right.Expression.Value -notmatch '^[A-Fa-f0-9]{64}\z') {
        throw 'Expected one literal $runtimeHash assignment in Launcher/VIVI.ps1.'
    }
    return $assignments[0].Right.Expression.Value
}

$allowed = @(
    'VIVI o7.exe', 'Launcher/VIVI.ps1', 'Launcher/Profile.ps1', 'Launcher/Portable.ps1',
    'Launcher/Window.xaml', 'Launcher/VIVI.ico', 'Launcher/Updates.ps1', 'Launcher/Install.ps1',
    'Launcher/RuntimeFiles.txt','Launcher/Becca.png','Runtime/Shaders.zip','Getting started.md','LICENSE.txt','Runtime/larp.exe')
$asset = 'VIVI-o7-win-x64.zip'
$utf8 = [Text.UTF8Encoding]::new($false,$true)
$files = @{}
$key = $rsa = $zip = $null
try {
    if ($PSCmdlet.ParameterSetName -eq 'Initialize') {
        if (!$Initialize) { throw 'Pass -Initialize to initialize the signing key.' }
        $key = Open-ViviSigningKey $true
        $rsa = [RSACng]::new($key)
        return [Convert]::ToBase64String($rsa.ExportSubjectPublicKeyInfo())
    }

    $sourceRoot = Get-ViviLocalDirectory $Folder $false
    $destRoot = Get-ViviLocalDirectory $Output $true
    if (($sourceRoot+'\').StartsWith(($destRoot+'\'),[StringComparison]::OrdinalIgnoreCase) -or
        ($destRoot+'\').StartsWith(($sourceRoot+'\'),[StringComparison]::OrdinalIgnoreCase)) {
        throw 'Use separate delivery and output directories.'
    }
    if ([Directory]::Exists($destRoot) -and @(Get-ChildItem -LiteralPath $destRoot -Force).Count) {
        throw 'The output directory must be empty.'
    }

    # Enumerate each known level separately. Never walk into an unapproved directory.
    foreach ($sub in '','Launcher','Runtime') {
        foreach ($item in Get-ChildItem -LiteralPath ([Path]::Combine($sourceRoot,$sub)) -Force) {
            $name = if ($sub) { "$sub/$($item.Name)" } else { $item.Name }
            if (($item.Attributes -band [FileAttributes]::ReparsePoint) -or $item.LinkType) {
                throw "Links are forbidden in delivery files ($name)."
            }
            if ($item.PSIsContainer) {
                if ($name -cnotin 'Launcher','Runtime') { throw "Unexpected directory $name" }
                continue
            }
            if ($name -cnotin $allowed -or $files.ContainsKey($name) -or !$item.Length) {
                throw "Unexpected, duplicate or empty file $name"
            }
            foreach ($stream in Get-Item -LiteralPath $item.FullName -Force -Stream '*') {
                if ($stream.Stream -cne ':$DATA') { throw "Unexpected data stream on $name" }
            }
            # Validate and compress the same open bytes. Block replacement and edits.
            $files[$name] = [File]::Open($item.FullName,'Open','Read','Read')
            if ($name -match '\.(ps1|xaml)$') {
                $text = Read-ViviText $files[$name]
                if ($text -match '(?i)[A-Z]:[\\/]+Users[\\/]+[^\\/\s]+[\\/]') {
                    throw "Private user path in $name"
                }
            }
        }
    }
    foreach ($name in $allowed) {
        if (!$files.ContainsKey($name)) { throw "Required file missing ($name)." }
    }
    $entry = [Diagnostics.FileVersionInfo]::GetVersionInfo($files['VIVI o7.exe'].Name)
    $actualVersion = '{0}.{1}.{2}.{3}' -f $entry.FileMajorPart,$entry.FileMinorPart,$entry.FileBuildPart,$entry.FilePrivatePart
    if (!$entry.FileVersion -or $actualVersion -cne "$Version.0") { throw "Entry file version $actualVersion differs from $Version.0." }
    $expected = Get-ViviRuntimeBinding (Read-ViviText $files['Launcher/VIVI.ps1'])
    $runtime = $files['Runtime/larp.exe']
    if ((Get-ViviSha256 $runtime) -ine $expected) { throw 'Runtime hash does not match launcher.' }

    $key = Open-ViviSigningKey $false
    $rsa = [RSACng]::new($key)
    $null = [Directory]::CreateDirectory($destRoot)
    $null = Get-ViviLocalDirectory $destRoot $false
    $zip = [File]::Open([Path]::Combine($destRoot,$asset),'CreateNew','ReadWrite','None')
    $archive = [ZipArchive]::new($zip,[ZipArchiveMode]::Create,$true,$utf8)
    try {
        foreach ($name in $allowed) {
            $member = $archive.CreateEntry($name,[CompressionLevel]::Optimal)
            $member.LastWriteTime = [DateTimeOffset]::new(2000,1,1,0,0,0,[TimeSpan]::Zero)
            $target = $member.Open()
            try { $files[$name].CopyTo($target) } finally { $target.Dispose() }
        }
    } finally { $archive.Dispose() }
    $zip.Flush($true)
    $zip.Position = 0
    $digest = Get-ViviSha256 $zip
    $manifest = [ordered]@{ version=$Version; sha256=$digest; size=$zip.Length; asset=$asset }
    $bytes = $utf8.GetBytes(($manifest | ConvertTo-Json -Compress))
    $signature = $rsa.SignData($bytes,[HashAlgorithmName]::SHA256,[RSASignaturePadding]::Pkcs1)
    if ($signature.Length -ne 384 -or !$rsa.VerifyData($bytes,$signature,[HashAlgorithmName]::SHA256,[RSASignaturePadding]::Pkcs1)) {
        throw 'Signature self-check failed.'
    }
    foreach ($extension in 'sig','json') {
        $stream = [File]::Open([Path]::Combine($destRoot,"VIVI-o7-update.$extension"),'CreateNew','Write','None')
        try {
            if ($extension -eq 'sig') { $stream.Write($signature) } else { $stream.Write($bytes) }
            $stream.Flush($true)
        } finally { $stream.Dispose() }
    }
    [pscustomobject]$manifest
} finally {
    if ($zip) { $zip.Dispose() }
    foreach ($file in $files.Values) { $file.Dispose() }
    if ($rsa) { $rsa.Dispose() }
    if ($key) { $key.Dispose() }
}
