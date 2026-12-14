#requires -Version 7.2
# Build a private Windows package from this source plus the two original UI images.
# An isolated fork key keeps local test builds separate from the release channel.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Destination,
    [Parameter(Mandatory)][string]$ArtworkZip,
    [switch]$VerifyOnly
)
$ErrorActionPreference='Stop'
if(!$IsWindows -or ![Environment]::Is64BitProcess){throw 'Use x64 PowerShell 7 on Windows.'}
$root=Split-Path -Parent $PSScriptRoot
$stage=[IO.Path]::GetFullPath($Destination)
if(Test-Path -LiteralPath $stage){throw 'Choose an unused output folder.'}
$meta=Get-Content -Raw -LiteralPath "$root\SOURCE.json"|ConvertFrom-Json
$archive=(Resolve-Path -LiteralPath $ArtworkZip).ProviderPath
if((Get-FileHash -LiteralPath $archive).Hash -ne 'F441E801AD2722E29559548F1AF4D01A96C108C51F4A0CF65EB72CB03A0C4E23'){throw 'Use the unmodified VIVI 1.3.0 win-x64 update ZIP for artwork.'}
$work="$stage\larp"
$pkg="$stage\App"
$ui="$pkg\Launcher"
$bin="$pkg\Runtime"
$fw="$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319"
$csc="$fw\csc.exe"
function Invoke-Checked([string]$File,[string[]]$Argv){
    & $File @Argv
    if($LASTEXITCODE -ne 0){throw "Command failed ($LASTEXITCODE) $File"}
}
function Digest([string]$File){(Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash}
function Write-Utf8([string]$File,[string]$Content){[IO.File]::WriteAllText($File,$Content,[Text.UTF8Encoding]::new($false))}
foreach($file in $meta.files){
    if($file.path -notmatch '^[a-zA-Z0-9_./-]+$' -or $file.path -match '(^/|(^|/)\.\.(/|$))'){throw 'Invalid overlay path.'}
    if((Digest "$root\source\$($file.path)") -ne $file.sha256){throw "Source mismatch at $($file.path)"}
}
foreach($folder in $stage,$pkg,$ui,$bin){[void][IO.Directory]::CreateDirectory($folder)}
$zip=[IO.Compression.ZipFile]::OpenRead($archive)
try{
    foreach($n in 'Becca.png','VIVI.ico'){
        $item=$zip.GetEntry("Launcher/$n")
        [IO.Compression.ZipFileExtensions]::ExtractToFile($item,"$ui\$n",$false)
    }
}finally{$zip.Dispose()}
foreach($f in Get-ChildItem "$PSScriptRoot\Launcher" -File){[IO.File]::Copy($f.FullName,"$ui\$($f.Name)")}
[IO.File]::Copy("$root\LICENSE","$pkg\LICENSE.txt")
[IO.File]::Copy("$PSScriptRoot\Getting started.md","$pkg\Getting started.md")
if($VerifyOnly){
    $entry=[IO.File]::ReadAllText("$PSScriptRoot\Entry.cs")
    if(!$entry.Contains((Digest "$ui\VIVI.ps1")) -or !$entry.Contains($meta.runtime_sha256.ToUpperInvariant())){throw 'Runtime or UI binding mismatch.'}
    $uiScript=[IO.File]::ReadAllText("$ui\VIVI.ps1")
    foreach($n in 'Becca.png','Profile.ps1','Install.ps1','Updates.ps1','Portable.ps1','Window.xaml'){
        if(!$uiScript.Contains((Digest "$ui\$n"))){throw "Bad UI digest for $n"}
    }
    'Source fingerprints, UI binding and display assets verified.'
    return
}
Invoke-Checked 'git' @('clone','--depth','1','--branch','v1.3.1','https://github.com/larpcity/larp.git',$work)
if((git -C $work rev-parse HEAD) -cne $meta.upstream_commit){throw 'Upstream tag moved. Check the pinned commit.'}
foreach($file in $meta.files){
    $dest=Join-Path $work $file.path
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
    [IO.File]::Copy("$root\source\$($file.path)",$dest,$true)
}
Push-Location $work
try{
    $env:CARGO_TARGET_DIR="$stage\target"
    $env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$stage=/vivi"+[char]31+"--remap-path-prefix=$env:USERPROFILE=/profile"+[char]31+'-Clink-arg=/PDBALTPATH:%_PDB%'
    Invoke-Checked cargo @('build','--release','--locked','-p','larp','--bin','larp')
}finally{Pop-Location}
[IO.File]::Copy("$stage\target\release\larp.exe","$bin\larp.exe")
# Regenerate the shader portion of the inventory using exactly the allowed paths.
$manifest="$ui\RuntimeFiles.txt"
$oldMap=Digest $manifest
$map=foreach($row in [IO.File]::ReadAllLines($manifest)){
    $hash,$size,$name=$row.Split(' ')
    if(!$name.StartsWith('shader-replace/')){$row;continue}
    $file=Get-Item -LiteralPath "$work\target\$name"
    "$(Digest $file) $($file.Length) $name"
}
[IO.File]::WriteAllLines($manifest,[string[]]$map,[Text.UTF8Encoding]::new($false))
$newMap=Digest $manifest
$z=[IO.Compression.ZipFile]::Open("$bin\Shaders.zip",'Create')
try{
    foreach($row in $map){
        $name=$row.Split(' ')[2]
        if($name.StartsWith('shader-replace/')){
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z,"$work\target\$name",$name)
        }
    }
}finally{$z.Dispose()}
# Use a per-user local development signing identity. The official private key is never distributed.
$tool=[IO.File]::ReadAllText("$PSScriptRoot\Sign-Release.ps1").Replace('VIVI-o7-stable-v1','VIVI-o7-local-development-v1')
Write-Utf8 "$stage\Sign-Local.ps1" $tool
$public=& "$stage\Sign-Local.ps1" -Initialize
$rsa=[Security.Cryptography.RSA]::Create()
try{
    $used=0
    $rsa.ImportSubjectPublicKeyInfo([Convert]::FromBase64String($public),[ref]$used)
    [IO.File]::WriteAllBytes("$stage\public.mod",$rsa.ExportParameters($false).Modulus)
}finally{$rsa.Dispose()}
$oldUi=Digest "$ui\VIVI.ps1"
$oldPortable=Digest "$ui\Portable.ps1"
$runtime=Digest "$bin\larp.exe"
Write-Utf8 "$ui\Portable.ps1" ([IO.File]::ReadAllText("$ui\Portable.ps1").Replace($oldMap,$newMap))
Write-Utf8 "$stage\Player.cs" ([IO.File]::ReadAllText("$PSScriptRoot\Player.cs").Replace($oldMap,$newMap))
$text=[IO.File]::ReadAllText("$ui\VIVI.ps1").Replace($oldPortable,(Digest "$ui\Portable.ps1")).Replace($meta.runtime_sha256.ToUpperInvariant(),$runtime)
$text=[regex]::Replace($text,"(?m)^\x24publicKey='[^']+'",('$publicKey='''+$public+''''))
Write-Utf8 "$ui\VIVI.ps1" $text
$entry=[IO.File]::ReadAllText("$PSScriptRoot\Entry.cs").Replace($oldUi,(Digest "$ui\VIVI.ps1")).Replace($meta.runtime_sha256.ToUpperInvariant(),$runtime)
Write-Utf8 "$stage\Entry.cs" $entry
$common=@('/nologo','/codepage:65001','/platform:x64','/target:winexe','/optimize+','/warnaserror+',"/win32icon:$ui\VIVI.ico")
Invoke-Checked $csc ($common+@('/r:System.Windows.Forms.dll','/r:System.Drawing.dll','/r:System.Web.Extensions.dll','/r:System.Xml.dll',"/out:$pkg\VIVI o7.exe","$stage\Entry.cs","$stage\Player.cs"))
$dist="$stage\Output"
& "$stage\Sign-Local.ps1" -Version '1.3.1' -Folder $pkg -Output $dist
$refs=foreach($dll in 'System','System.Xml','System.Core','System.Drawing','System.IO.Compression','System.IO.Compression.FileSystem','System.Management','System.Web.Extensions','System.Net.Http','System.Windows.Forms','System.Xaml','Microsoft.CSharp','WPF\WindowsBase','WPF\PresentationCore','WPF\PresentationFramework'){"/r:$fw\$dll.dll"}
$resources=@("/resource:$PSScriptRoot\Setup.xaml,Layout","/resource:$dist\VIVI-o7-update.json,Manifest","/resource:$dist\VIVI-o7-update.sig,Signature","/resource:$dist\VIVI-o7-win-x64.zip,Bundle","/resource:$stage\public.mod,Modulus","/resource:$manifest,Inventory")
Invoke-Checked $csc ($common+$refs+$resources+@("/out:$dist\VIVI-o7-Setup.exe","$PSScriptRoot\Setup.cs","$PSScriptRoot\Package.cs","$PSScriptRoot\Providers.cs","$PSScriptRoot\Checks.cs"))
"Built local test installer in $dist"
