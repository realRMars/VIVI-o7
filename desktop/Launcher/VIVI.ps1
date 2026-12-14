#requires -Version 7.2
[CmdletBinding()]
param([string]$Preview, [switch]$Check, [switch]$AfterPrepare, [switch]$SessionFailed, [switch]$AfterPlay, [string]$ReturnId)
$ErrorActionPreference='Stop'
$dir=$PSScriptRoot
$profileLib=Join-Path $dir 'Profile.ps1'
$profileFile=Join-Path $dir 'Preferences.json'
$layout=Join-Path $dir 'Window.xaml'
$lime='#CAFF00'
$script:go=$false
$script:page='Home'
function Test-ViviFile([string]$path,[string]$digest) {
    if(!(Test-Path -LiteralPath $path -PathType Leaf) -or (Get-FileHash -LiteralPath $path).Hash -cne $digest){throw "Verify the local copy of $([IO.Path]::GetFileName($path))."}
}
Test-ViviFile $layout '61262FB9DB0A8B45B434801F5ABF747406FBE30A3119F4F5085647D9C8E0B694'
Test-ViviFile $profileLib 'E4FEF3DDC22794E9729BBDD1E61C14D68D7C1AA8F4D7070EA519F90BFC9072DE'
. $profileLib

$portableScript=Join-Path $dir 'Portable.ps1'
Test-ViviFile $portableScript '639381C50AF4E3487798D96EFE15A659561AFCE35F2A5F77D13FC113259C36A7'
. $portableScript
$runtimeHash='F09CF12C8EAAB53F50676B213A389DF9531E506545F35340ACF10F517D7D1D63'
$private=$false
$script:trial=$false
if(($AfterPlay -and $AfterPrepare) -or ($SessionFailed -and !$AfterPrepare) -or (($AfterPlay -or $AfterPrepare) -and ($private -or $Preview -or $Check -or $ReturnId -cnotmatch '\A[0-9]{8}-[0-9]{9}-[0-9a-f]{32}\z')) -or
   (!$AfterPlay -and !$AfterPrepare -and $ReturnId)){throw 'Unexpected session return arguments.'}
$viviVersion='1.3.1'
$publicKey='MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEAuyl0e8ZRtjt7blSrn6mgZaez7z1UMSna+2vZm7vFfxtucUqRSeGRNtp85IHvfChOOfoH+O3IN0QE946tOxTEL4DZkwhWv4zUF523jg5C5FZfEazphBaiNJI2U12x7Eq1xXBCxY4OtSJBfW5jX2GKd3JASLBg/7IyztTkHAp+uYPjldbDoEdlgNB0l66ua346giTgrWZLI6AM33uE6/fq3jbB9fKB8QIRHaV0o0IuPo8FkQo6N5EjXRetUTe6mRejwzSj3ZL3zRiWeLIrbgDr3N/MWM148K71Lc0Q52U9PgIMQl5naTc1uWI6z1ymu4Bmtby6KmqbDh7KnTATu65fXG42KN+GB+NvMEFewIF0WQdvcWfi8CuNzfcwQKsgyXIzwyi7Hn0AwOFG/5tTIYPXypfFeldHb2X4gZQ034wRVuxwwX1LMhVZU8ONmABYYuTjuVrGSr+4lLHnd9mEHZF+rPBPxVhfyhoEfG2T9CQ6zHSz+fEEbjPlO3h017CbFGIJAgMBAAE='
$componentHashes=@{
    'Updates.ps1'='D26F27FAD9DF45D7E2D9112E364291B5C47D98A39304E9818FB64C2DB80E211A'
    'Portable.ps1'='639381C50AF4E3487798D96EFE15A659561AFCE35F2A5F77D13FC113259C36A7'
    'Install.ps1'='3AFF6B0F66D4E35659F18F8D17B603A1C317B08655F6FF52E1D5742ED9A3C0B3'
}
foreach($k in $componentHashes.Keys){ Test-ViviFile (Join-Path $dir $k) $componentHashes[$k] }
. "$dir\Updates.ps1"
. "$dir\Install.ps1"
$rules=Get-ViviOptions
$pages='Home','Setup','Graphics','Frames','Controls','Hud','Patches','Sources','Support'
$script:drag=$null
$script:runtimeFile=''
$script:titleFile=''
$script:dirty=$false
$script:go=$false
$script:canPlay=$false
$history=$null
$script:repeat=$false
$player=Get-ViviPortableRoot
$updateWarning=$false
if(!$Preview -and !$Check -and !$AfterPlay -and !$AfterPrepare){
    try{
        $entry=Get-ViviNextEntry $player $viviVersion $publicKey
        if($entry){
            $psi=[Diagnostics.ProcessStartInfo]::new($entry)
            $psi.WorkingDirectory=[IO.Path]::GetDirectoryName($entry)
            $psi.UseShellExecute=$false
            $null=[Diagnostics.Process]::Start($psi)
            return
        }
    }catch{$updateWarning=$true}
}
$cachePath=Join-Path $player 'cache'
if($AfterPlay){
    try{
        $finished=Get-ViviFinishedSession $ReturnId $runtimeHash
        $history=$finished.Log
    }catch{$history=$null}
    if($finished -and $finished.Meta.exit_code -eq 0){
        try{$merged=Sync-ViviFinishedSettings $finished.Meta}catch{$syncIssue=$true}
    }
}else{$history=Get-ViviPortableLog}
    $profileFile=Join-Path $player 'Preferences.json'
    $localPaths=Join-Path $player 'Locations.json'
    if(!$Preview -and [IO.File]::Exists($localPaths)){
        try{
            $script:appliedPaths=(Get-FileHash -LiteralPath $localPaths).Hash
            $lastFiles=[IO.File]::ReadAllText($localPaths)|ConvertFrom-Json
            Test-ViviFile $localPaths $script:appliedPaths
            $script:runtimeFile=[string]$lastFiles.runtime
            $script:titleFile=[string]$lastFiles.title
        }catch{$script:runtimeFile=$script:titleFile=''}
    }
    # Only use the bundled runtime when it has the matching release fingerprint
    # and its verified shader set. The original file is never overwritten.
    $bundled=Join-Path (Split-Path $dir) 'Runtime\larp.exe'
    if(!$Preview -and [IO.File]::Exists($bundled) -and [IO.Directory]::Exists((Join-Path (Split-Path $bundled) 'shader-replace')) -and
       (Get-FileHash -LiteralPath $bundled).Hash -ceq $runtimeHash){
        $script:runtimeFile=$bundled
    }
Add-Type -AssemblyName PresentationFramework
function New-ViviSplash {
    $file=Join-Path $dir 'Becca.png'
    Test-ViviFile $file '8C9186CD2DBD8BBE98B107875117D639BAC363A6D5B8E721BAF9E30E5211CF31'
    $surface=[Windows.Window]::new()
    $surface.Title='VIVI o7'
    $surface.WindowStyle='None'
    $surface.ResizeMode='NoResize'
    $surface.AllowsTransparency=$true
    $surface.ShowInTaskbar=$false
    $surface.WindowStartupLocation='CenterScreen'
    $surface.Background=[Windows.Media.Brushes]::Transparent
    $surface.Opacity=0
    $display=[Windows.SystemParameters]::WorkArea
    $surface.Width=[Math]::Min(820,[Math]::Min($display.Width*0.84,$display.Height*1.35))
    $photo=[Windows.Media.Imaging.BitmapImage]::new()
    $photo.BeginInit()
    $photo.CacheOption='OnLoad'
    $photo.UriSource=[Uri]::new($file)
    $photo.EndInit()
    $photo.Freeze()
    $surface.Height=$surface.Width*$photo.PixelHeight/$photo.PixelWidth
    $img=[Windows.Controls.Image]::new()
    $img.Source=$photo
    [Windows.Media.RenderOptions]::SetBitmapScalingMode($img,'HighQuality')
    $surface.Content=$img
    $fade=[Windows.Media.Animation.DoubleAnimationUsingKeyFrames]::new()
    foreach($pair in @(@(0,0.0),@(450,1.0),@(1550,1.0),@(2000,0.0))){
        $key=[Windows.Media.Animation.KeyTime]::FromTimeSpan([TimeSpan]::FromMilliseconds($pair[0]))
        $ease=[Windows.Media.Animation.KeySpline]::new(0.42,0,0.58,1)
        $null=$fade.KeyFrames.Add([Windows.Media.Animation.SplineDoubleKeyFrame]::new($pair[1],$key,$ease))
    }
    $fade.Duration=[Windows.Duration]::new([TimeSpan]::FromSeconds(2))
    $surface.Tag=$fade
    $surface.Add_ContentRendered({
        param($sender,$evt)
        $target=$sender
        $anim=$sender.Tag
        $anim.Add_Completed({if($target.IsVisible){$target.Close()}}.GetNewClosure())
        $sender.BeginAnimation([Windows.UIElement]::OpacityProperty,$anim)
    })
    $surface.Add_MouseLeftButtonDown({param($sender,$evt) $sender.Close()})
    $surface.Add_KeyDown({param($sender,$evt) if($evt.Key -eq 'Escape'){$sender.Close()}})
    return $surface
}
if(!$Check -and !$AfterPlay -and !$AfterPrepare){
    $splash=New-ViviSplash
    if($Preview){
        if($splash.Tag.KeyFrames.Count -ne 4 -or $splash.Tag.Duration.TimeSpan.TotalMilliseconds -ne 2000 -or
            $splash.Content.Source.PixelWidth -lt 1200){throw 'Splash art or timing mismatch.'}
    }else{
        $null=$splash.ShowDialog()
    }
    $splash.Content=$null
    $splash=$null
}
# Pick a display candidate until a local render log identifies the adapter.
# Do not let an old driver, another runtime or a missing WMI field break startup.
function Get-ViviPanelHardware($Devices,[string]$Log,[string]$Fingerprint,[bool]$Lab){
    $available=@(foreach($gpu in $Devices){
        if(!$gpu -or !([string]$gpu.Name).Trim()){continue}
        $driver=([string]$gpu.Driver).Trim()
        $vendor=([string]$gpu.Vendor).ToUpperInvariant()
        $memory=if($gpu.Bytes -gt 0 -and $gpu.Bytes -lt 2TB){[long]$gpu.Bytes}else{0L}
        [pscustomobject]@{Name=([string]$gpu.Name).Trim();Driver=$driver;Vendor=$vendor;Bytes=$memory}
    })
    $canRead=$Log -and [IO.File]::Exists($Log)
    if($canRead -and !$Lab){
        try{
            Confirm-ViviLocalPath $Log
            $record=[IO.Path]::ChangeExtension($Log,'json')
            Confirm-ViviLocalPath $record
            if(![IO.File]::Exists($record) -or [IO.FileInfo]::new($record).Length -gt 256KB){throw 'Missing runtime record.'}
            $meta=[IO.File]::ReadAllText($record)|ConvertFrom-Json
            $canRead=$meta.retired -and $meta.exit_code -eq 0 -and $meta.runtime_sha256 -eq $Fingerprint
        }catch{$canRead=$false}
    }
    $known=@($available|Where-Object {$_.Driver})
    $offers=Get-ViviOffers $available ''
    if($canRead -and $known.Count){
        try{
            $matched=Get-ViviOffers $known $Log
            if($matched.Verified){
                $offers=$matched
                $offers.All=$available
            }
        }catch{}
    }
    if(!$offers.Verified -and $available.Count){
        # On hybrid laptops the iGPU can be the only one with a memory value.
        $sorted=@($available|Sort-Object -Descending -Property @{Expression={[int]($_.Name -match '(?i)\b(?:RTX|GTX)\s*\d+|\bRadeon(?:\(TM\))?\s+(?:Pro\s+)?RX\s*\d+|\bArc(?:\(TM\))?\s+(?:Pro\s+)?[AB]\d{3}')}},Bytes)
        $offers.Card=$sorted[0]
    }
    if($offers.Verified -and $offers.Card.Vendor -ne '10DE' -and $offers.Card.Name -notmatch 'NVIDIA'){
        $offers.Max.dlss=0
    }
    return $offers
}
function Get-ViviPanelDevices {
    try { Get-ViviDevices } catch {
        # Some drivers leave PNPDeviceID empty. Keep usable names without
        # guessing VRAM from the truncated Windows AdapterRAM field.
        try {
            foreach($d in Get-CimInstance Win32_VideoController -OperationTimeoutSec 3 -ErrorAction Stop){
                if(!$d.Name -or ($null -ne $d.ConfigManagerErrorCode -and $d.ConfigManagerErrorCode -ne 0)){continue}
                $vendor=if($d.PNPDeviceID -match 'VEN_([0-9A-F]{4})'){$Matches[1]}else{''}
                [pscustomobject]@{Name=$d.Name;Driver=$d.DriverVersion;Vendor=$vendor;Bytes=0L}
            }
        }catch{}
    }
}
function Get-ViviSystemDetails {
    $cpu='CPU unavailable'
    $ram='RAM unavailable'
    $os='Windows'
    try{
        $model=(Get-ItemPropertyValue -LiteralPath 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString -ErrorAction Stop).Trim() -replace '\s+',' '
        if($model){$cpu=$model}
    }catch{}
    try{
        $bytes=(Get-CimInstance Win32_PhysicalMemory -Property Capacity -OperationTimeoutSec 2 -ErrorAction Stop|Measure-Object Capacity -Sum).Sum
        if($bytes -gt 0){$ram='{0:0.#} GiB RAM' -f ($bytes/1GB)}
    }catch{}
    try{
        $win=Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' -ErrorAction Stop
        $edition=if([int]$win.CurrentBuildNumber -ge 22000){'11'}elseif([int]$win.CurrentBuildNumber -ge 10240){'10'}else{''}
        $os=("Windows $edition $($win.DisplayVersion)   /   Build $($win.CurrentBuildNumber)").Trim()
    }catch{}
    return [pscustomobject]@{CPU=$cpu;RAM=$ram;OS=$os}
}
function Get-ViviStackFolder {
    if($script:runtimeFile){return [IO.Path]::GetDirectoryName($script:runtimeFile)}
    if([IO.File]::Exists($bundled)){return [IO.Path]::GetDirectoryName($bundled)}
    return ''
}
function Get-ViviLibrary([string]$Folder,[string]$Relative){
    if(!$Folder){return '—'}
    try{
        $file=Join-Path $Folder $Relative
        Confirm-ViviLocalPath $file
        if(![IO.File]::Exists($file)){return 'Missing'}
        $v=[Diagnostics.FileVersionInfo]::GetVersionInfo($file)
        if($v.FileMajorPart){return "$($v.FileMajorPart).$($v.FileMinorPart).$($v.FileBuildPart)"}
        return 'Version unknown'
    }catch{return 'Unavailable'}
}
$hardware=Get-ViviPanelHardware @(Get-ViviPanelDevices) $history $runtimeHash $private
$pcInfo=if(!$Check){Get-ViviSystemDetails}

function Read-ViviStarter {
    $starter=Get-ViviDefaults
    if(!$private){
        # Start with the measured 559 profile. Other adapters get the portable upscaler.
        if($hardware.Card.Name -match 'RTX 3070 Laptop GPU'){$starter.stream_pool='3977'}
        $starter.dry_gain='8' 
        $starter.directional_shadow_quality='ultra' 
        if(!$hardware.Card -or $hardware.Card.Name -notmatch 'NVIDIA.*RTX'){$starter.upscaler='fsr'}
    }
    return $starter
}
$script:appliedDigest=$null
if([IO.File]::Exists($profileFile) -and ($private -or !$Preview)){
    $script:appliedDigest=(Get-FileHash -LiteralPath $profileFile).Hash
    $script:options=Get-ViviPreferences $profileFile
    Test-ViviFile $profileFile $script:appliedDigest
}else{$script:options=Read-ViviStarter}
$cacheState=Get-ViviCacheState $cachePath $hardware.Card.Driver
function Get-PlayerArgs {
    return @{Runtime=$script:runtimeFile;Title=$script:titleFile;Hash=$runtimeHash;Choices=$script:options}
}
function Confirm-Player {
    Confirm-ViviHardware $script:options $hardware
    $params=Get-PlayerArgs
    $null=Test-ViviPortable @params
}
if($Check){Confirm-Player;return}
$window=[Windows.Markup.XamlReader]::Parse([IO.File]::ReadAllText($layout))
function View([string]$name){$window.FindName($name)}
function Status([string]$text,[string]$subtitle='Latest save    •    Manual close    •    No recording'){
    (View Status).Text=$text
    (View Status).ToolTip=$text
    (View Substatus).Text=$subtitle
}

$script:historyShown=$false
function Set-SetupView {
    $card=$hardware.Card
    $name=if($card){$card.Name}else{'GPU unknown'}
    $mem=if($card.Bytes){'{0:0.##} GiB dedicated' -f ($card.Bytes/1GB)}else{'VRAM unknown'}
    (View DeviceName).Text=$name -replace '^NVIDIA GeForce ',''
    (View DeviceName).ToolTip=(@($hardware.All|ForEach-Object {"$($_.Name)  /  $($_.Driver)"}) -join [Environment]::NewLine)
    (View DeviceRam).Text=$mem
    (View DeviceLabel).Text=if($hardware.Verified){'LAST RENDER GPU'}else{'DETECTED GPU'}
    (View Adapter).Text=$name
    $driver=if($card.Driver){'Driver '+$card.Driver}else{'Driver unknown'}
    (View AdapterDetail).Text=if($card){"$mem    /    $driver"}else{'Windows could not identify this adapter.'}
    (View AdapterDetail).ToolTip=(View AdapterDetail).Text
    (View Adapter).ToolTip=(View DeviceName).ToolTip
    $other=@($hardware.All|Where-Object {$_ -ne $card}|ForEach-Object {$_.Name})
    (View OtherGpu).Text=if($other.Count){'Also detected    '+($other -join '   •   ')}elseif($hardware.Verified){'Matched to your last session.'}else{'Active adapter confirmed after play.'}
    (View OtherGpu).ToolTip=(View DeviceName).ToolTip
    (View CardHeader).Text=if($hardware.Verified){'LAST RENDER GPU'}else{'DETECTED GPU'}
    (View CpuModel).Text=$pcInfo.CPU
    (View CpuModel).ToolTip=$pcInfo.CPU
    (View RamDetail).Text=$pcInfo.RAM+'    /    PowerShell '+$PSVersionTable.PSVersion.ToString()
    (View WindowsDetail).Text=$pcInfo.OS
    $rootBin=Get-ViviStackFolder
    $d3d=Get-ViviLibrary $rootBin 'D3D12\D3D12Core.dll'
    $dlss=Get-ViviLibrary $rootBin 'dlss\nvngx_dlss.dll'
    $fsr=Get-ViviLibrary $rootBin 'fsr\amd_fidelityfx_upscaler_dx12.dll'
    (View Libraries).Text=if($rootBin){"Direct3D 12   $d3d      •      DLSS   $dlss      •      FSR   $fsr"}else{'Select the VIVI runtime to see installed versions.'}
    (View Libraries).ToolTip='Installed files only. The runtime checks support on the active GPU at launch.'
    (View RunTag).Text="VIVI o7    /    PREVIEW 560"

    try{
        if($cachePath -and [IO.Directory]::Exists($cachePath)){
            $disk=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($cachePath))
            $decoded=0L
            foreach($file in 'data.bin','index.bin'){
                $part=[IO.FileInfo]::new("$cachePath\dstorage\$file")
                if($part.Exists){$decoded+=$part.Length}
            }
            (View CacheLine).ToolTip=('Decoded asset cache    {0:N1} GiB    /    {1:N1} GiB free on {2}' -f ($decoded/1GB),($disk.AvailableFreeSpace/1GB),$disk.Name)
        }
    }catch{}
    (View CacheLine).Text=switch($cacheState){Found {'Compiled files found'} Empty {'First compilation expected'} default {'Cache status unavailable'}}
        (View RunBanner).Text='P L A Y E R    /    L O C A L'
        if(!$script:historyShown){
            (View LastRun).Text=''
            (View StatsHeader).Text='Getting started'
            (View Stats).Visibility='Collapsed'
            (View Welcome).Visibility='Visible'
        }
        (View SetupNote).Text='Select your own executable. Your saves, settings and logs stay on this PC.'
        foreach($kind in 'Runtime','Title'){
            $p=if($kind -eq 'Runtime'){$script:runtimeFile}else{$script:titleFile}
            $field=View ($kind+'Value')
            $field.Text=if($p){[IO.Path]::GetFileName($p)}else{'Choose a file'}
            $field.ToolTip=$p
        }
        $script:canPlay=([IO.File]::Exists($script:runtimeFile) -and [IO.File]::Exists($script:titleFile))
        (View Play).Content=if(!$script:canPlay){'Set up files   →'}elseif($AfterPlay){'▶   PLAY AGAIN'}else{'▶    PLAY'}
        if($script:canPlay){(View WelcomeTitle).Text='Your files are selected';(View WelcomeBody).Text='Choose Apply once, then Play. Your first shader build may take a while. After a session with enough gameplay, this panel shows how real FPS changed and where long frames occurred.'}
        if($script:canPlay){Status 'Files selected' 'Play verifies this build and its dependencies.'}else{Status 'Choose your local files' 'Open Your system to finish setup.'}
}
function Request-ViviCompilation {
    $now=Get-ViviCacheState $cachePath $hardware.Card.Driver
    if($now -ne 'Empty'){return $true}
    $message="VIVI needs to compile shaders and graphics pipelines. The first launch can take a long time. Please leave the window open while it works."+[Environment]::NewLine+[Environment]::NewLine+"Later launches should be faster because VIVI saves compiled files. New scenes or a driver update can still require more work."
    if($Preview -or $Check){return $false}
    return ([Windows.MessageBox]::Show($window,$message,'VIVI o7   •   First compilation','OKCancel','Information') -eq [Windows.MessageBoxResult]::OK)
}
function Add-ViviLine($parent,$points,$stroke,$fill,$thick,$opacity) {
    $shape=[Windows.Shapes.Polyline]::new()
    $shape.Points=$points
    $shape.Stroke=$stroke
    $shape.StrokeThickness=$thick
    $shape.Fill=$fill
    $shape.Opacity=$opacity
    $shape.IsHitTestVisible=$false
    $null=$parent.Children.Add($shape)
}
# A static wireframe, painted once. No UI animation thread follows the game.
function Add-ViviTerrain {
    $canvas=View Art
    $rows=@()
    for($row=0;$row -le 20;$row++){
        $t=$row/20.0
        $pt=[Windows.Media.PointCollection]::new()
        for($j=0;$j -le 100;$j++){
            $x=$j*8.1
            $a=($x-431-24*$t)/108.0
            $b=($x-769+17*$t)/98.0
            $z=68*[Math]::Exp(-$a*$a)+72*[Math]::Exp(-$b*$b)+10*[Math]::Sin($x/27+$t*4)+6*[Math]::Sin($x/14-$t)
            $y=153+$t*136-($z*(1.0+0.12*$t))
            $pt.Add([Windows.Point]::new($x,$y))
        }
        $rows+=,$pt
        if(!$row){
            $poly=$pt.Clone()
            $poly.Add([Windows.Point]::new(810,350))
            $poly.Add([Windows.Point]::new(0,350))
            Add-ViviLine $canvas $poly '#00000000' '#111A18' 0 1
        }
        Add-ViviLine $canvas $pt '#D0FF23' 'Transparent' $(if(!$row){1.5}else{0.8}) (0.78-$t*0.57)
    }
    for($j=1;$j -lt 100;$j+=2){
        $pt=[Windows.Media.PointCollection]::new()
        foreach($line in $rows){$pt.Add($line[$j])}
        Add-ViviLine $canvas $pt '#ABEB3E' 'Transparent' 0.65 0.36
    }
}
# Each timing line describes the same report as the next host FPS line.
# Use the same draw thresholds and three-report warm-up as the numbered tests.
# No in-game sampler. Refuse truncated summaries instead of labelling partial
# history as a full session.
function Read-ViviBusySamples([string]$File){
    if([IO.FileInfo]::new($File).Length -gt 64MB){throw 'This session log is too large for the launcher summary.'}
    $warm=-1
    $pending=$null
    $prior=$null
    $lines=0
    foreach($raw in [IO.File]::ReadLines($File)){
        if(++$lines -gt 250000){throw 'Too many lines for the launcher summary.'}
        if(!$raw.Contains('host') -or $raw.Length -gt 16384){continue}
        $line=$raw -replace '(?:\x1B\[|\x9B)[0-?]*[ -/]*[@-~]',''
        if($line -notmatch '^\s*(?:(?<time>\d{4}-\d\d-\d\dT\S+)\s+)?(?:INFO\s+)?(?:larp_gpu::)?host:\s+(?<body>.+)$'){continue}
        $body=$Matches.body
        $stamp=$Matches.time
        if($body.StartsWith('times between presents over ')){
            $pending=$null
            if($body -match '^times between presents over (\d+) frames: [^;]*\blongest (\d+(?:\.\d+)?)(?: ms)?(?:;|\s*$)'){
                $pending=@{frames=[int]$Matches[1];worst=[double]$Matches[2]}
                if($body -match '^[^;]*\b95th percentile (\d+(?:\.\d+)?)\b'){$pending.p95=[double]$Matches[1]}
                if($body -match ';\s*window_us=([1-9]\d{0,12})\s*$'){$pending.us=[long]$Matches[1]}
            }
            continue
        }
        if($body -notmatch '^(\d+(?:\.\d+)?) fps, \d+(?:\.\d+)? ms/frame .*?, (\d+) draws/frame;'){continue}
        $rate=[double]$Matches[1]
        $draws=[int]$Matches[2]
        $row=$pending
        $pending=$null
        $now=$null
        if($stamp){
            $parsed=[DateTimeOffset]::MinValue
            if([DateTimeOffset]::TryParse($stamp,[cultureinfo]::InvariantCulture,[Globalization.DateTimeStyles]::AssumeUniversal,[ref]$parsed)){$now=$parsed}
        }
        $seconds=if($now -and $prior){($now-$prior).TotalSeconds}else{0.0}
        $prior=$now
        if($warm -lt 0 -and $draws -ge 2000){$warm=3}
        if($warm -lt 0){continue}
        if($warm -gt 0){$warm--;continue}
        if($draws -lt 2000){continue}
        if(!$row -or $row.frames -le 0 -or $rate -le 0){throw 'Incomplete gameplay timing report.'}
        # Older plain logs omit timestamps. Weight their measured rates by frames.
        if($row.us){$seconds=$row.us/1000000.0;$rate=$row.frames/$seconds}
        elseif($seconds -le 0){$seconds=$row.frames/$rate}
        [pscustomobject]@{frames=$row.frames;seconds=$seconds;fps=$rate;draws=$draws;worst_ms=$row.worst;p95_ms=$row.p95}
    }
}

function Get-ViviGameplayWindows([object[]]$Rows){
    $skip=-1
    foreach($r in $Rows){
        if($skip -lt 0 -and $r.draws -ge 2000){$skip=3}
        if($skip -lt 0){continue}
        if($skip -gt 0){$skip--;continue}
        if($r.draws -ge 2000){$r}
    }
}
function Measure-ViviSamples([object[]]$Samples){
    if(!$Samples.Count){return}
    $split=if($Samples.Count -ge 60){30}else{[int][math]::Floor($Samples.Count/2)}
    $light=$lightHits=$severe=$busyFrames=0L
    $busySeconds=0.0
    $early=$later=$dense=$frames=0L
    $elapsed=$firstTime=$denseTime=0.0
    $firstFrames=0L
    $worst=0.0
    for($i=0;$i -lt $Samples.Count;$i++){
        $s=$Samples[$i]
        if($s.frames -le 0 -or $s.seconds -le 0 -or $null -eq $s.worst_ms -or $s.worst_ms -lt 0){throw 'Incomplete timing data.'}
        if($s.draws -lt 3000){
            $light++
            if($s.worst_ms -ge 100){$lightHits++}
        }else{
            $busyFrames+=$s.frames
            $busySeconds+=$s.seconds
        }
        if($s.worst_ms -ge 200){$severe++}
        $frames+=$s.frames
        $elapsed+=$s.seconds
        $worst=[math]::Max($worst,[double]$s.worst_ms)
        if($s.draws -ge 6500){$dense+=$s.frames;$denseTime+=$s.seconds}
        if($i -lt $split){$firstFrames+=$s.frames;$firstTime+=$s.seconds}
        if($s.worst_ms -ge 100){if($i -lt $split){$early++}else{$later++}}
    }
    $endCount=$Samples.Count-$split
    $first=if($split){$firstFrames/$firstTime}
    $last=($frames-$firstFrames)/($elapsed-$firstTime)
    $denseRate=if($denseTime -gt 0){$dense/$denseTime}
    $trend=if(!$split){'One gameplay sample'}elseif($Samples.Count -ge 60){
        'First 30   {0:N1} FPS    →    Later   {1:N1} FPS' -f $first,$last
    }else{
        'First {0}   {1:N1} FPS    →    Last {2}   {3:N1} FPS' -f $split,$first,$endCount,$last
    }
    $busyRate=if($busySeconds -gt 0){$busyFrames/$busySeconds}
    $hitches="100 ms+    $($early+$later)/$($Samples.Count) windows    •    $lightHits light    •    $severe at 200 ms+"
    [pscustomobject]@{FPS=$frames/$elapsed;Dense=$denseRate;Worst=$worst;Split=$split;EarlyFPS=$first;LateFPS=$last
        Light=$light;LightHits=$lightHits;Severe=$severe;BusyFPS=$busyRate;EarlyHits=$early;LateHits=$later;Trend=$trend;Hitches=$hitches}
}

function Show-ViviTimeline([object[]]$Samples,$Summary){
    $plot=View Plot
    $plot.Children.Clear()
    $pts=[Windows.Media.PointCollection]::new()
    $ceiling=[math]::Max(34.0,[double]($Samples|Measure-Object fps -Maximum).Maximum)
    # Draw the amber ticks as a single shape, even for long sessions.
    $ticks=[Windows.Media.StreamGeometry]::new()
    $path=$ticks.Open()
    $step=752.0/[math]::Max(1,$Samples.Count-1)
    try{
        for($i=0;$i -lt $Samples.Count;$i++){
            $x=if($Samples.Count -eq 1){378.0}else{2.0+$i*$step}
            $p=[Windows.Point]::new($x,(56-53*$Samples[$i].fps/$ceiling))
            $pts.Add($p)
            if($Samples[$i].worst_ms -ge 100){
                $path.BeginFigure([Windows.Point]::new($x,57),$false,$false)
                $path.LineTo([Windows.Point]::new($x,62),$true,$false)
            }
        }
    }finally{$path.Close()}
    $ticks.Freeze()
    if($pts.Count -gt 1){
        $area=$pts.Clone()
        $area.Add([Windows.Point]::new(754,56))
        $area.Add([Windows.Point]::new(2,56))
        Add-ViviLine $plot $area 'Transparent' '#212D1D' 0 1
        if($Summary.Split){
            $divider=[Windows.Shapes.Line]::new()
            $divider.X1=$divider.X2=2.0+($Summary.Split-0.5)*$step
            $divider.Y2=56
            $divider.Stroke='#64717A'
            $divider.StrokeDashArray='2,3'
            $null=$plot.Children.Add($divider)
        }
        Add-ViviLine $plot $pts '#C9FF00' 'Transparent' 1.65 1
    }else{
        $point=[Windows.Shapes.Ellipse]::new()
        $point.Width=$point.Height=6
        $point.Fill='#C9FF00'
        [Windows.Controls.Canvas]::SetLeft($point,375)
        [Windows.Controls.Canvas]::SetTop($point,($pts[0].Y-3))
        $null=$plot.Children.Add($point)
    }
    $target=[Windows.Shapes.Line]::new()
    $target.X2=756
    $target.Y1=$target.Y2=56-53*30.0/$ceiling
    $target.Stroke='#A0AF77'
    $target.StrokeDashArray='4,5'
    $null=$plot.Children.Add($target)
    $marked=$Summary.EarlyHits+$Summary.LateHits
    if($marked){
        $marks=[Windows.Shapes.Path]::new()
        $marks.Data=$ticks
        $marks.Stroke='#FFB55F'
        $marks.StrokeThickness=[math]::Min(3.0,[math]::Max(1.0,$step*0.55))
        $null=$plot.Children.Add($marks)
    }
    (View TrendLabel).Text=$Summary.Trend
    (View HitchLabel).Text=$Summary.Hitches
    (View HitchLabel).Foreground=if($marked){'#FFBF78'}else{'#BCC5CD'}
    $tip=@(
        "Real FPS excludes generated frames."
        if($Summary.Split){"The vertical divider separates the earlier samples from the later ones."}
        "Each amber tick marks a sample containing at least one frame of 100 ms or longer."
        "$marked of $($Samples.Count) samples had a hitch. Multiple hitches in one sample count once."
        "Graph and worst frame include lighter scenes from 2,000 draws per frame. Each sample spans about five seconds."
        "Light scenes had $($Summary.LightHits) of $($Summary.Light) samples at 100 ms or longer. Busy FPS starts at 3,000 draws."
        ('Across all plotted samples    {0:N2} real FPS' -f $Summary.FPS)
        "Dense scenes average at least 6,500 draws per frame."
        "Startup is excluded. Scene complexity can change between periods."
    ) -join [Environment]::NewLine
    if($Samples[-1].p95_ms){$tip+=[Environment]::NewLine+('Last plotted sample only    95th percentile {0:N1} ms' -f $Samples[-1].p95_ms)}
    (View TrendCaption).ToolTip=$tip
    (View TrendPlot).ToolTip=$tip
    (View TrendLabel).ToolTip=$tip
    (View HitchLabel).ToolTip=$tip
    (View Stats).Visibility='Visible'
    (View Welcome).Visibility='Collapsed'
}

function Get-ViviGenerationSummary($Request,$Provider,$Timed,$Contexts) {
    # A live F10 edit can override the initial request. GPU passes establish
    # use, but neither allocating a context nor the request proves output FPS.
    $names=@{fsr='FSR';dlss='DLSS';mvfg='MVFG';ditto='DittoSR'}
    $used=@($Timed | Where-Object {$_ -and $names.ContainsKey([string]$_)} |
        ForEach-Object {$names[$_]} | Select-Object -Unique)
    $start=if($Request -eq 'off'){'FG OFF AT START'}
        elseif($Request -match '^[2-6]x$'){
            $name=if($Provider -and $names.ContainsKey([string]$Provider)){$names[$Provider]}else{'FG'}
            "$name $Request REQUESTED"
        }else{'REAL FRAMES'}
    $label=$start
    $info='FPS counts real frames only.'
    if($used.Count){
        $label=if($used.Count -eq 1 -and $used[0] -eq 'MVFG'){'MVFG USED'}elseif($used.Count -eq 1){"$($used[0]) FG USED"}else{'MULTIPLE FG MODES'}
        $info="$start. GPU timings recorded frame generation by $($used -join ', ') during this session. $info"
    }elseif(@($Contexts | Where-Object {$_ -and $names.ContainsKey([string]$_)}).Count){
        $label='FG INITIALIZED'
        $info="$start. A generator was initialized. No frame generation passes were measured. $info"
    }
    [pscustomobject]@{Label=$label;Detail=$info}
}

function Format-ViviOption($key,$value){
    switch ($key){
        'style' {if($value -eq 'new'){return 'VIVI o7'};return 'Classic'}
        'exposure' {if($value -eq 'default'){return 'Default'};return "$value EV"}
        'console_mode' {if($value -eq 'series-x'){return 'Series X'};return 'Series S'}
        'output_mode' {return (@{'1080p'='1920 × 1080';'1440p'='2560 × 1440';'2160p'='3840 × 2160'})[$value]}
        'panel_corner' {return (@{'custom'='Custom';'status'='Below stars & ammo';'top-right'='Right • adaptive';'top-left'='Top left';'bottom-right'='Bottom right';'bottom-left'='Bottom left'})[$value]}
        'upscaler' {return $value.ToUpperInvariant()}
        'frame_generation' {if($value -eq 'off'){return 'Off'};return $value.Replace('x','×')}
        'frame_generator' {if($value -eq 'ditto'){return 'DittoSR'};return $value.ToUpperInvariant()}
        'perf_overlay' {return (@{'mini'='Compact';'1'='Detailed';'0'='Off'})[$value]}
        'panel_small_detail' {if ($value -eq '1'){return 'On'}return 'Off'}
        {$_ -in 'panel_scale','panel_opacity'} {return "$value%"}
        {$_ -in 'dry_gain','haptics_gain'} {return ('{0:+0;-0;0} dB' -f [int]$value)}
        'stream_pool' {if($value -eq '3977'){return '3,977 MiB'};return 'Auto'}
        'frame_rate' {if($value -eq 'uncapped'){return 'Uncapped'};return "$value FPS"}
        default {return [cultureinfo]::InvariantCulture.TextInfo.ToTitleCase($value.Replace('-',' '))}
    }
}


# Only the first settings-manager snapshot contains game defaults. Launch
# preferences and later readbacks can already contain the player's edits.
function Read-ViviGameDefaults {
    if(!$history -or ![IO.File]::Exists($history)){return}
    try{
            $id=[IO.Path]::GetFileNameWithoutExtension($history)
            $finished=Get-ViviFinishedSession $id $runtimeHash
            if($finished.Log -cne $history -or $finished.Meta.exit_code -ne 0 -or !$script:appliedPaths -or
               $finished.Meta.locations_sha256 -cne $script:appliedPaths){return}
            $mode=$finished.Meta.settings.console_mode
        if($mode -cnotin 'series-s','series-x'){return}
        $started=$false
        $remaining=512
        foreach($line in [IO.File]::ReadLines($history)){
            if(--$remaining -lt 0){break}
            if($line -cmatch '^launch\s+.*?--console (series-[sx])(?:\s|$)'){
                if($Matches[1] -cne $mode){return}
                $started=$true
            }
            if($started -and $line -cmatch "^settings\s+the title's own values: (.+)$"){
                $values=@{}
                foreach($entry in $Matches[1].Split(',')){
                    if($entry.Trim() -cmatch '^([a-z_]+)=(on|off|low|medium|high|ultra|custom|special|-?[0-9]{1,6}(?:\.[0-9]{1,8})?)$'){
                        $key=$Matches[1]
                        if($rules[$key] -ccontains 'default'){$values[$key]=$Matches[2]}
                    }
                }
                return @{Console=$mode;Values=$values;Title=$script:titleFile;Runtime=$script:runtimeFile}
            }
        }
    }catch{
        # Missing or unmatched history makes the default unknown. Choosing
        # a value still works and Reset restores inheritance.
        return
    }
}

# These are renderer defaults, independent of console profile (settings.rs).
$script:layerDefaults=@{exposure='0.0';upscaler_sharpening='off';texture_detail='full'
    film_grain='on';vignette='on';lens_flares='on';weather_fix='off'}
$script:starterDefaults=Read-ViviStarter
$script:gameDefaults=Read-ViviGameDefaults
function Get-ViviDefaultValue([string]$key,[string]$mode){
    if($script:starterDefaults[$key] -cne 'default'){return $script:starterDefaults[$key]}
    if($script:layerDefaults.ContainsKey($key)){return $script:layerDefaults[$key]}
    $record=$script:gameDefaults
    if($record -and $mode -ceq $record.Console -and $record.Title -ceq $script:titleFile -and $record.Runtime -ceq $script:runtimeFile){
        return $record.Values[$key]
    }
}
function Get-ViviEffectiveValue([string]$key,$profile){
    if($profile[$key] -cne 'default'){return $profile[$key]}
    return Get-ViviDefaultValue $key $profile.console_mode
}

# Keep the inherited marker in storage. It is never a step on the arrows.
# Returning to the original value should not create an explicit override.
function Step-ViviChoice([string]$key,[string]$direction,$list){
    $current=$script:options[$key]
    $inherited=$list -ccontains 'default'
    if($inherited){
        $list=@($list | Where-Object {$_ -cne 'default'})
        $base=Get-ViviDefaultValue $key $script:options.console_mode
        if($current -ceq 'default'){
            $script:inheritOnReturn[$key]=$true
            $current=$base
        }
    }
    $step=if($direction -ceq 'Next'){1}else{-1}
    $i=[array]::IndexOf($list,$current)
    if($i -ge 0){
        $new=$list[($i+$step+$list.Count)%$list.Count]
    }else{
        # A recorded value can be between two allowed presets, e.g. 0.8.
        # Step to its nearest neighbour in the requested direction.
        $new=if($step -gt 0){$list[0]}else{$list[-1]}
        if($current -match '^-?\d+(\.\d+)?$' -and !($list -notmatch '^-?\d+(\.\d+)?$')){
            $near=@($list | Where-Object {([double]$_-[double]$current)*$step -gt 0} |
                Sort-Object {[math]::Abs([double]$_-[double]$current)})
            if($near.Count){$new=$near[0]}
        }
    }
    if($inherited -and $script:inheritOnReturn[$key] -and $new -ceq $base){return 'default'}
    return $new
}

function Show-ViviChoice([string]$key){
    $raw=$script:options[$key]
    $base=Get-ViviDefaultValue $key $script:options.console_mode
    $value=if($raw -ceq 'default'){$base}else{$raw}
    $shown=if($base){Format-ViviOption $key $base}else{'Unknown'}
    $text=if($value){Format-ViviOption $key $value}else{'Game setting'}
    $source=if($script:starterDefaults[$key] -cne 'default'){'Launcher baseline'}
        elseif($script:layerDefaults.ContainsKey($key)){'Renderer default'}
        elseif($base){'Game default at startup for this console profile'}
        else{'No matching session has supplied this game setting yet.'}
    $label=View ('Default_'+$key)
    $label.Text="Default  $shown"
    $label.ToolTip=if($base){"$source  •  $shown"}else{$source}
    $row=View ('Value_'+$key)
    $row.Text=$text
    $row.ToolTip=if($raw -ceq 'default'){"Inherited  •  $text"}else{$text}
    if($rules[$key] -ccontains 'default'){
        $button=View ('Restore_'+$key)
        $button.IsEnabled=$raw -cne 'default'
        $button.ToolTip=if($base){"Restore $shown, then press Apply."}else{'Restore the game setting, then press Apply.'}
    }
}

function Restore-ViviChoice([string]$key){
    if($rules[$key] -cnotcontains 'default'){return}
    $script:options[$key]='default'
    Redraw-Vivi
    Set-ViviDirty
}

function Read-PlayerTiming {
    if(!$history -or !$hardware.Verified -or ![IO.File]::Exists($history)){return}
    $rec=[IO.Path]::ChangeExtension($history,'json')
    Confirm-ViviLocalPath $history
    Confirm-ViviLocalPath $rec
    if(![IO.File]::Exists($rec) -or [IO.FileInfo]::new($rec).Length -gt 256KB){return}
    $meta=[IO.File]::ReadAllText($rec)|ConvertFrom-Json -AsHashtable
    if(!$meta.retired -or $meta.exit_code -ne 0 -or $meta.runtime_sha256 -ne $runtimeHash){return}
    $samples=@(Read-ViviBusySamples $history)
    if(!$samples.Count){return}
    $summary=Measure-ViviSamples $samples
    $script:reference=$meta.settings
    $script:fpsRef=$summary.BusyFPS
    (View StatsHeader).Text='Your last session'
    $request=$meta.settings.frame_generation
    $last=Get-ViviGenerationSummary $request $meta.settings.frame_generator $null $null
    (View LastRun).Text=$last.Label
    (View LastRun).ToolTip=$last.Detail
    (View realFps).Text=if($null -ne $summary.BusyFPS){'{0:N2}' -f $summary.BusyFPS}else{'—'}
    (View denseFps).Text=if($null -ne $summary.Dense){'{0:N2}' -f $summary.Dense}else{'—'}
    (View worst).Text='{0:N1}' -f $summary.Worst
    # The public log has no whole-device peak. Use measured frame time here.
    (View FourthTitle).Text='Average frame'
    (View FourthCaption).Text='Milliseconds'
    (View vram).Text='{0:N1}' -f (1000.0/$summary.FPS)
    Show-ViviTimeline $samples $summary
    $script:historyShown=$true
}
# Keep the comparison independent of the in-place edits to $script:options.
# The Win32 call is synchronous and runs only when the panel redraws or saves.
# A failed read leaves both counters unknown. Never turn a failure into zero.
function Reset-ViviSavedLoad {
    $script:savedRuntime=$script:runtimeFile
    $script:savedTitle=$script:titleFile
    $script:savedTrial=[bool]$script:trial
    $script:savedLoad=@{}
    $script:inheritOnReturn=@{}
    foreach($k in $script:options.Keys){$script:savedLoad[$k]=$script:options[$k]}
}
Reset-ViviSavedLoad
$script:needsProfile=!$script:appliedDigest -or (!$private -and (!$script:appliedPaths -or $lastFiles.runtime -cne $script:runtimeFile -or $lastFiles.title -cne $script:titleFile))
$script:capacityNative=$false
try{
    if(!('Vivi.SystemCapacity' -as [type])){
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Vivi {
    public static class SystemCapacity {
        [StructLayout(LayoutKind.Sequential)]
        public struct Info {
            public uint Size;
            public UIntPtr CommitTotal, CommitLimit, CommitPeak, PhysicalTotal, PhysicalAvailable;
            public UIntPtr SystemCache, KernelTotal, KernelPaged, KernelNonpaged, PageSize;
            public uint Handles, Processes, Threads;
        }
        [DllImport("kernel32.dll", ExactSpelling=true)]
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool K32GetPerformanceInfo(out Info info, uint bytes);
        public static ulong[] Read() {
            Info p;
            if (!K32GetPerformanceInfo(out p, (uint)Marshal.SizeOf(typeof(Info)))) return null;
            ulong page = p.PageSize.ToUInt64(), limit = p.CommitLimit.ToUInt64(), used = p.CommitTotal.ToUInt64();
            if (page == 0 || limit == 0 || p.PhysicalTotal.ToUInt64() == 0) return null;
            checked {
                return new ulong[] { page * p.PhysicalAvailable.ToUInt64(), page * (limit > used ? limit - used : 0) };
            }
        }
    }
}
'@ -ErrorAction Stop
    }
    $script:capacityNative=$true
}catch{}
function Get-ViviRoom {
    if(!$script:capacityNative){return}
    try{
        $sample=[Vivi.SystemCapacity]::Read()
        if($sample.Count -eq 2){return @{ram=[long]$sample[0];commit=[long]$sample[1]}}
    }catch{}
}
function Get-ViviLoadIncreases($before,$after,[bool]$trial){
    if($after.stream_pool -eq '3977' -and $before.stream_pool -ne $after.stream_pool){'fixed streaming pool'}
    if($before.console_mode -eq 'series-s' -and $after.console_mode -eq 'series-x'){'Series X'}
    if([int]$after.output_mode.TrimEnd('p') -gt [int]$before.output_mode.TrimEnd('p')){'higher output resolution'}
    $scales=@('ultra performance','performance','balanced','quality','ultra quality','native')
    if($scales.IndexOf($after.upscaler_mode) -gt $scales.IndexOf($before.upscaler_mode)){'higher render scale'}
    $steps=@('off','2x','3x','4x','5x','6x')
    if($trial -or $steps.IndexOf($after.frame_generation) -gt $steps.IndexOf($before.frame_generation)){'more generated frames'}
    $levels=@('2 levels down','1 level down','full')
    if($levels.IndexOf((Get-ViviEffectiveValue texture_detail $after)) -gt $levels.IndexOf((Get-ViviEffectiveValue texture_detail $before))){'higher texture detail'}
    $quality=@('low','medium','high','ultra')
    foreach($k in (Get-ViviVisualKeys)){
        $old=$quality.IndexOf((Get-ViviEffectiveValue $k $before))
        if($old -ge 0 -and $quality.IndexOf((Get-ViviEffectiveValue $k $after)) -gt $old){
            'higher image quality'
            break
        }
    }
}
function Get-ViviPressure($room,$peakMiB,$dedicatedBytes,$budgetMiB){
    # Advisory thresholds only. Prior board use includes other applications.
    if($room -and $room.ram -lt 2GB){'Windows has less than 2 GiB of RAM available.'}
    if($room -and $room.commit -lt 4GB){'Windows has less than 4 GiB left before its current commit limit.'}
    if($null -ne $budgetMiB -and $budgetMiB -le 512){"The lowest GPU budget headroom in the last session was $budgetMiB MiB."}
    elseif($dedicatedBytes -gt 0 -and $peakMiB*1MB -ge .90*$dedicatedBytes){'Peak device usage reached at least 90% of dedicated VRAM last time.'}
}
function Show-ViviRoom {
    $room=Get-ViviRoom
    foreach($field in 'ram','commit'){
        $label=View ($field+'Room')
        $label.Text=if($room){'{0:0.#} GiB' -f ($room[$field]/1GB)}else{'—'}
        $label.Foreground=if($room -and (($field -eq 'ram' -and $room.ram -lt 2GB) -or ($field -eq 'commit' -and $room.commit -lt 4GB))){'#FFB55F'}else{'#E9EDEE'}
    }
    $script:roomNotes=@(Get-ViviPressure $room $script:peakRef $hardware.Card.Bytes $script:headroom)
    $script:loadChanges=@(Get-ViviLoadIncreases $script:savedLoad $script:options $script:trial)
    (View MemoryLabel).Foreground=if($script:peakRef -and (($null -ne $script:headroom -and $script:headroom -le 512) -or ($hardware.Card.Bytes -gt 0 -and $script:peakRef*1MB -ge .90*$hardware.Card.Bytes))){'#FFB55F'}else{'#E9EDEE'}
}
function Confirm-ViviRoom([bool]$playing){
    Show-ViviRoom
    $changes=@(Get-ViviLoadIncreases $script:savedLoad $script:options ($playing -and $script:trial))
    if(!$changes.Count -or !$script:roomNotes.Count){return $true}
    $gap=[Environment]::NewLine+[Environment]::NewLine
    $action=if($playing){'Continue anyway?'}else{'Apply these settings anyway?'}
    $message=($script:roomNotes -join [Environment]::NewLine)+$gap+"Your changes may need more memory ($($changes -join ', ')). If memory runs out, the game could stutter or close. Close other apps or reduce these settings to leave more room."+$gap+$action
    if([Windows.MessageBox]::Show($window,$message,'VIVI o7   •   Check memory','YesNo','Warning','No') -eq 'Yes'){return $true}
    Status 'Changes still open' 'Review memory in the sidebar. Nothing was saved or started.'
    return $false
}
function Show-ResourceMeter {
    Show-ViviRoom
    $o=$script:options
    $plan=New-ViviPlan $o ("[picture]"+[Environment]::NewLine+'upscaler = dlss'+[Environment]::NewLine+'frame_generation = off'+[Environment]::NewLine+'upscaler_mode = performance'+[Environment]::NewLine+'frame_rate = 60')
    $a,$b=$plan.Render -split 'x'
    $ow,$oh=$plan.Output -split 'x'
    $pixels=([double]$a * [double]$b)/([double]$ow*[double]$oh)
    (View PixelLabel).Text=('{0:N0}%' -f (100*$pixels))
    (View PixelBar).Width=160*$pixels
    (View InternalRes).Text="$a × $b   /   $($o.output_mode)"
    (View MemoryReadout).Visibility=if($script:peakRef -and $hardware.Card.Bytes){'Visible'}else{'Collapsed'}
    (View MemoryBar).Width=0
    (View MemoryLabel).Text='—'
    if($script:peakRef -and $hardware.Card.Bytes){
        $fraction=$script:peakRef*1MB/$hardware.Card.Bytes
        (View MemoryLabel).Text=('{0:N1} GiB' -f ($script:peakRef/1024))
        (View MemoryBar).Width=160*[math]::Min(1.0,$fraction)
        (View MemoryBar).Background=if($fraction -ge .9){'#FFB55F'}else{'#79C8EB'}
    }
    $changed=@()
    if($script:reference){
        foreach($k in (Get-ViviVisualKeys)){if(($script:reference[$k] ?? 'default') -cne $o[$k]){$changed+=$k}}
        if(($script:reference.weather_fix ?? 'default') -ne $o.weather_fix -or ($script:reference.external_mods ?? 'off') -ne $o.external_mods -or ($o.external_mods -eq 'on' -and $script:reference.mod_order -ne $o.mod_order)){$changed+='patches'}
        if(($script:reference.console_mode ?? 'series-s') -ne $o.console_mode){$changed+='console_mode'}
        if(($script:reference.output_mode ?? '1080p') -ne $o.output_mode){$changed+='output_mode'}
        foreach($k in 'upscaler','upscaler_mode','upscaler_sharpening','texture_detail','motion_blur','vignette','film_grain','lens_flares','frame_rate','display_mode','frame_generation'){
            if($script:reference[$k] -ne $o[$k]){$changed+=$k}
        }
        if($script:trial -or ($o.frame_generation -ne 'off' -and $o.frame_generator -ne $script:reference.frame_generator)){$changed+='generator'}
    }
    $note='Play to measure this profile.'
    $timing='No gameplay data on this adapter yet.'
    (View ObservedRate).Text='No FPS data yet'
    if($script:fpsRef){
        $ms=1000.0/$script:fpsRef
        $note=if($changed.Count){'Changed profile. Last results are reference only.'}else{'Last matching settings. Results vary by scene.'}
        $timing=('Last busy scenes averaged {0:N1} real FPS and {1:N1} ms per frame.' -f $script:fpsRef,$ms)
        (View ObservedRate).Text=('Last {0:N1} FPS  {1:N1} ms' -f $script:fpsRef,$ms)
    }
    $headroom=if($null -ne $script:headroom){" Lowest observed GPU budget headroom was $($script:headroom) MiB."}else{''}
    $budget=if($o.frame_rate -ne 'uncapped'){1000.0/[int]$o.frame_rate}
    (View ResourceDetail).Text="$timing$headroom Frame time excludes input and display latency."
    $fgExtra=if($script:trial -or $o.frame_generation -ne 'off'){'  •  Extra GPU work for generated frames'}else{''}
    (View GraphicsHint).Text=if($null -eq $budget){"No VIVI pacing delay. Game, display and driver limits may still apply.$fgExtra"}else{'{0:N1} ms at the cap   •   {1}{2}' -f $budget,$note,$fgExtra}
    if($script:tuning){
        (View GraphicsHint).Text='In F10, hold V or R3 to preview. Sun shadows and options below it are experimental.'
    }
    (View ResourceStrip).ToolTip="$note $timing$headroom Render pixels are relative to the selected output. Available RAM and space before the Windows commit limit refresh when you change or apply settings. The counters overlap, so adding them overstates available memory."
}
function Get-ViviPendingCount {
    $count=0
    foreach($k in $script:options.Keys){if($script:savedLoad[$k] -cne $script:options[$k]){$count++}}
    if($script:runtimeFile -cne $script:savedRuntime){$count++}
    if($script:titleFile -cne $script:savedTitle){$count++}
    if($script:trial -ne $script:savedTrial){$count++}
    if($script:autoChoice -ne $script:auto){$count++}
    return $count
}
function Show-ViviApply {
    Update-ViviFilter
    $count=Get-ViviPendingCount
    $script:dirty=$count -gt 0
    $button=View Apply
    $button.IsEnabled=$script:dirty -or $script:needsProfile
    $button.Content=if($script:dirty){"Apply   •   $count"}else{'Apply'}
    $button.Foreground=if($button.IsEnabled){$lime}else{'#ACB8C4'}
    $button.ToolTip=if($script:dirty){"$count pending. Apply before playing or preparing shaders."}elseif($script:needsProfile){'Apply to create a local profile.'}else{'No pending changes.'}
}
function Set-ViviDirty {
    Show-ViviApply
    if(!$script:dirty -and !$script:needsProfile){Status 'No pending changes';return}
    if($script:roomNotes.Count -and $script:loadChanges.Count){
        Status 'Check memory before applying' 'These changes may need more memory. See the sidebar.'
    }else{Status 'Pending changes' 'Choose Apply to save. Play uses applied settings only.'}
}
function Test-ViviApplied {
    Show-ViviApply
    if($script:dirty -or $script:needsProfile){
        Status 'Choose Apply first' 'Your changes are still open. Nothing has started.'
        $null=(View Apply).Focus()
        return $false
    }
    Test-ViviFile $profileFile $script:appliedDigest
    if(!$private){Test-ViviFile $localPaths $script:appliedPaths}
    return $true
}

function Draw-Placement {
    $p=$script:options
    $s=View Sample
    $s.Visibility=if($p.perf_overlay -eq '0'){'Collapsed'}else{'Visible'}
    $s.Background=[Windows.Media.SolidColorBrush]::new([Windows.Media.Color]::FromArgb([byte]([int]$p.panel_opacity*2.55),3,7,11))
    $big=$p.perf_overlay -eq '1'
    $detail=$p.panel_small_detail -eq '1'
    (View SmallStats).Visibility=if($detail -or $big){'Visible'}else{'Collapsed'}
    (View MoreStats).Visibility=if($big){'Visible'}else{'Collapsed'}
    $scale=[double]$p.panel_scale/100
    $w,$h,$pad=if($big){288,422,12}elseif($detail){(222*1080/941),(55*1080/941),17}else{(138*1080/941),(38*1080/941),17}
    $w=$s.Width=[Math]::Ceiling($w*$scale)
    $h=$s.Height=[Math]::Ceiling($h*$scale)
    $dx=1920-$w; $dy=1080-$h
    $x=if($p.panel_corner -in 'bottom-right','top-right','status'){$dx-$pad}else{$pad}
    $y=if($p.panel_corner -like 'bottom*'){$dy-$pad}elseif($p.panel_corner -eq 'status' -or ($p.panel_corner -eq 'top-right' -and !$big)){[Math]::Min(216.0,$dy)}else{$pad}
    if($p.panel_corner -eq 'custom'){
        $x=[Math]::Floor(($dx*[int]$p.panel_x+500)/1000)
        $y=[Math]::Floor(($dy*[int]$p.panel_y+500)/1000)
    }
    [Windows.Controls.Canvas]::SetLeft($s,$x)
    [Windows.Controls.Canvas]::SetTop($s,$y)
    (View HudCoords).Text="X  $x     Y  $y     /     1920 × 1080"
    $overlaps=@()
    foreach($zone in @(@(28,30,380,142,'objectives'),@(1500,22,386,170,'upper right'),@(27,742,440,312,'map'),@(1416,880,474,174,'prompts'),@(515,921,880,120,'subtitles'))){
        if($x -lt ($zone[0]+$zone[2]) -and ($x+$w) -gt $zone[0] -and $y -lt ($zone[1]+$zone[3]) -and ($y+$h) -gt $zone[1]){$overlaps+=$zone[4]}
    }
    (View Overlap).Text=if($p.perf_overlay -eq '0'){'Counter off. Click the preview to enable it.'}elseif((View Backdrop).Source){'Check clearance on your screenshot'}elseif($overlaps.Count){'May cover '+($overlaps -join ', ')}else{'Clear of the marked areas'}
    (View Overlap).Foreground=if($overlaps.Count -and !(View Backdrop).Source){'#FFC568'}else{$lime}
}
function Place-Vivi([double]$X,[double]$Y) {
    $s=View Sample
    if($script:options.perf_overlay -eq '0'){$script:options.perf_overlay='mini';Draw-Placement}
    $script:options.panel_corner='custom'
    $script:options.panel_x=[string][math]::Round(1000*[math]::Clamp($X/(1920-$s.Width),0.0,1.0))
    $script:options.panel_y=[string][math]::Round(1000*[math]::Clamp($Y/(1080-$s.Height),0.0,1.0))
    (View Value_panel_corner).Text='Custom'
    (View Value_perf_overlay).Text=Format-ViviOption perf_overlay $script:options.perf_overlay
    Draw-Placement
    Set-ViviDirty
}
function Get-ViviSteps([string]$provider) {
    $cap=$hardware.Max[$provider]
    if($null -eq $cap){$cap=if($provider -in 'fsr','ditto','dlss'){2}else{6}}
    'off'
    for($i=2;$i -le $cap;$i++){"$($i)x"}
}
function Redraw-Vivi {
    $p=$script:options
    foreach($k in $rules.Keys){
        if($k -notin 'panel_x','panel_y','mod_order'){Show-ViviChoice $k}
    }
    (View DryGainInfo).Text=if($p.dry_mute -eq 'on'){
        'Muted. Your gain and peak settings will apply when you unmute.'
    }else{
        '0 dB keeps the original volume. High gain can distort loud voices.'
    }
    Draw-Placement
    $mode=Format-ViviOption upscaler_mode $p.upscaler_mode
    $tech=$p.upscaler.ToUpperInvariant()
    (View OverviewMode).Text="$(Format-ViviOption output_mode $p.output_mode)    /    $tech $mode"
    $gen=Format-ViviOption frame_generator $p.frame_generator
    $mult=Format-ViviOption frame_generation $p.frame_generation
    $rt=Format-ViviOption console_mode $p.console_mode
    (View OverviewEffects).Text=if($p.frame_generation -eq 'off'){"$rt    •    Frame generation off"}else{"$rt    •    $gen $mult requested"}
    (View OfferTitle).Text=if($hardware.Verified){'LAST CHECK    /    SAME GPU AND DRIVER'}else{'SUPPORT    /    CHECKED BY THE RUNTIME AT STARTUP'}
    foreach($id in 'fsr','mvfg','dlss','ditto'){
        $n=$hardware.Max[$id]
        $b=View ('Use_'+$id)
        $b.IsEnabled=$null -eq $n -or $n -gt 0
        $b.Content=if($null -eq $n){'Unverified'}elseif(!$n){'Unavailable'}elseif($n -eq 2){'2×'}else{"2× – $n×"}
        $b.Foreground=if($id -eq $p.frame_generator -and $b.IsEnabled){$lime}else{'#E5E9EC'}
        $b.ToolTip=if($b.IsEnabled){"Select this provider. Set the multiplier above to enable it."}else{"The previous runtime check found no support for this provider."}
    }
    $allowed=@(Get-ViviSteps $p.frame_generator)
    (View Next_frame_generation).IsEnabled=(View Prev_frame_generation).IsEnabled=$allowed.Count -gt 1 -or $p.frame_generation -ne 'off'
    (View FrameAdvice).Text=if($p.frame_generation -eq 'off'){'Off by default. Choose a generator, then choose a multiplier to enable it.'}elseif($p.frame_generation -notin $allowed){'This setting is unavailable. Change the multiplier before playing.'}else{"$gen $mult requested. Look for smooth motion and check input delay."}
    Show-ResourceMeter

}
# Index once. Search is local to the draft, with no timer or game polling.
$script:visualIndex=[ordered]@{}
$script:reviewVisual=$false
$script:visualGroups=@((View VisualScroll).Content.Children | Where-Object {$_ -is [Windows.Controls.TextBlock]})
foreach($k in (Get-ViviVisualKeys)){
    $grid=(View ('Value_'+$k)).Parent.Parent
    $title=$grid.Children[0].Children[0]
    $hint=$grid.Children[0].Children[1]
    $script:visualIndex[$k]=@{Row=$grid;Title=$title;Hint=$hint;Help=$hint.Text
        Search="$($title.Text) $($hint.Text) $k $($k.Replace('_',' '))"}
}
function Format-ViviReview($key,$profile){
    $val=Get-ViviEffectiveValue $key $profile
    if(!$val){return 'Game setting'}
    $name=Format-ViviOption $key $val
    if($profile[$key] -ceq 'default'){return "$name (default)"}
    return $name
}
function Update-ViviFilter {
    if(!$script:tuning){return}
    $inputBox=View FindVisual
    $query=$inputBox.Text.Trim()
    $changes=@($script:visualIndex.Keys | Where-Object {$script:savedLoad[$_] -cne $script:options[$_]})
    if(!$changes.Count){$script:reviewVisual=$false}
    $review=$script:reviewVisual
    $inputBox.IsEnabled=!$review
    (View ClearVisual).IsEnabled=!$review -and $inputBox.Text.Length -gt 0
    foreach($header in $script:visualGroups){$header.Visibility=if($query -or $review){'Collapsed'}else{'Visible'}}
    $count=0
    foreach($key in $script:visualIndex.Keys){
        $item=$script:visualIndex[$key]
        $edited=$key -in $changes
        $show=if($review){$edited}else{$item.Search.IndexOf($query,[StringComparison]::OrdinalIgnoreCase) -ge 0}
        $item.Row.Visibility=if($show){'Visible'}else{'Collapsed'}
        if(!$show){continue}
        $count++
        $item.Title.Foreground=if($edited){$lime}else{'#F4F5F6'}
        if($review){
            $old=Format-ViviReview $key $script:savedLoad
            $new=Format-ViviReview $key $script:options
            $item.Hint.Text="Saved   $old    →    $new"
            $item.Hint.ToolTip=$item.Help
        }else{
            $item.Hint.Text=$item.Help
            $item.Hint.ToolTip=$null
        }
    }
    (View FindCount).Text=if($review){'Before  →  after'}elseif(!$count){'No matches'}else{"$count of $($script:visualIndex.Count)"}
    $switch=View ReviewVisual
    $switch.Content=if($review){if($query){'Back to results'}else{'All settings'}}else{"Review edits   ·   $($changes.Count)"}
    $switch.IsEnabled=(View UndoVisual).IsEnabled=$changes.Count -gt 0
    $switch.Foreground=if($switch.IsEnabled){$lime}else{'#ACB8C4'}
}
(View FindVisual).Add_TextChanged({Update-ViviFilter;(View VisualScroll).ScrollToTop()})
(View ClearVisual).Add_Click({(View FindVisual).Clear();$null=(View FindVisual).Focus()})
(View ReviewVisual).Add_Click({
    $script:reviewVisual=!$script:reviewVisual
    Update-ViviFilter
    (View VisualScroll).ScrollToTop()
})
(View UndoVisual).Add_Click({
    foreach($key in $script:visualIndex.Keys){
        $script:options[$key]=$script:savedLoad[$key]
        $script:inheritOnReturn[$key]=$script:options[$key] -ceq 'default'
    }
    Redraw-Vivi
    Set-ViviDirty
    (View VisualScroll).ScrollToTop()
})
(View ToggleVisuals).Add_Click({
    $script:tuning=!$script:tuning
    (View VisualRows).Visibility=(View ResetVisuals).Visibility=if($script:tuning){'Visible'}else{'Collapsed'}
    (View BasicRows).Visibility=if($script:tuning){'Collapsed'}else{'Visible'}
    (View ToggleVisuals).Content=if($script:tuning){'←   Graphics'}else{'Image tuning   →'}
    (View GraphicsTitle).Text=if($script:tuning){'Image tuning'}else{'Graphics'}
    Update-ViviFilter
    Redraw-Vivi
})
(View ResetVisuals).Add_Click({
    foreach($key in (Get-ViviVisualKeys)){$script:options[$key]='default'}
    Redraw-Vivi
    Set-ViviDirty
})
function Select-Generator($id) {
    $script:trial=$false
    if($id -eq $script:options.frame_generator){Redraw-Vivi;return}
    if($id -ne $script:options.frame_generator){
        $script:options.frame_generator=$id
        $script:options.frame_generation='off'
        Redraw-Vivi;Set-ViviDirty
    }
}
function Shift-ViviOption([string]$name){
    $direction,$key=$name.Split('_',2)
    $list=$rules[$key]
    if($key -eq 'frame_generation'){$list=@(Get-ViviSteps $script:options.frame_generator)}
    if($key -eq 'frame_generator'){$list=@($list|Where-Object {$null -eq $hardware.Max[$_] -or $hardware.Max[$_] -gt 0})}
    if(!$list.Count){return}
    $new=Step-ViviChoice $key $direction $list
    if($key -eq 'frame_generator'){Select-Generator $new;return}
    $script:options[$key]=$new
    Redraw-Vivi
    Set-ViviDirty
}
function Show-ViviPage($nextPage){
    foreach($id in $pages){
        $active=$id -eq $nextPage
        (View $id).Visibility=if($active){'Visible'}else{'Collapsed'}
        (View ('Nav'+$id)).Foreground=if($active){$lime}else{'#ABB2BA'}
        (View ('Nav'+$id)).Background=if($active){'#242B1B'}else{'Transparent'}
    }
    $script:page=$nextPage
    if($nextPage -eq 'Patches'){Show-ViviModOrder}
}

function Save-ViviChoices {
    if($Preview -or $Check -or $script:go){return}
    Show-ViviApply
    if(!$script:dirty -and !$script:needsProfile){return}
    if($script:runningCheck -and $script:autoChoice -ne $script:auto){Status 'Update check in progress' 'Apply your changes when it finishes.';return}
    Confirm-ViviHardware $script:options $hardware
    if(!(Confirm-ViviRoom $false)){return}
    if($script:appliedDigest){Test-ViviFile $profileFile $script:appliedDigest}
    elseif([IO.File]::Exists($profileFile)){throw 'Another window created a profile. Reopen VIVI before applying.'}
    if(!$private){
        Confirm-ViviLocalPath $player
        if($script:appliedPaths){Test-ViviFile $localPaths $script:appliedPaths}
        elseif([IO.File]::Exists($localPaths)){throw 'Your file choices changed. Reopen VIVI before applying.'}
        $null=[IO.Directory]::CreateDirectory($player)
        $tmp=Join-Path $player ([guid]::NewGuid().ToString('N')+'.tmp')
        [IO.File]::WriteAllText($tmp,(@{runtime=$script:runtimeFile;title=$script:titleFile}|ConvertTo-Json))
        [IO.File]::Move($tmp,$localPaths,$true)
        $script:appliedPaths=(Get-FileHash -LiteralPath $localPaths).Hash
    }
    Set-ViviPreferences $profileFile $script:options
    $script:appliedDigest=(Get-FileHash -LiteralPath $profileFile).Hash
    $script:needsProfile=$false
    Reset-ViviSavedLoad
    $changedUpdates=!$private -and $script:auto -ne $script:autoChoice
    if($changedUpdates){
        $oldPolicy=$script:auto
        try{$script:auto=$script:autoChoice;Write-UpdateOption}
        catch{$script:auto=$oldPolicy;Show-ViviApply;throw}
    }
    Show-ViviApply
    Show-ViviRoom
    Status 'Settings applied' 'Ready to play. Your choices are saved on this PC.'
    if($script:trial){throw 'Invalid session mode.'}
    if($changedUpdates -and $script:auto){Start-UpdateCheck $true}
}
function Show-ViviError($problem){
    if($Preview){throw $problem}
    Status 'Check your settings' $problem.Exception.Message
    $null=[Windows.MessageBox]::Show($window,$problem.Exception.Message,'VIVI o7','OK','Warning')
}
foreach($k in $rules.Keys){
    if($k -in 'panel_x','panel_y','mod_order'){continue}
    if($rules[$k] -ccontains 'default'){
        $restore=View ('Restore_'+$k)
        [Windows.Automation.AutomationProperties]::SetName($restore,("Reset "+$k.Replace('_',' ')))
        $restore.Add_Click({param($sender,$args) Restore-ViviChoice $sender.Name.Substring(8)})
    }
    foreach($dirName in 'Prev','Next'){
        (View ($dirName+'_'+$k)).Add_Click({param($sender,$args) Shift-ViviOption $sender.Name})
    }
}
foreach($name in $pages){
    (View ('Nav'+$name)).Add_Click({param($sender,$args) Show-ViviPage ($sender.Name.Substring(3))})
}
foreach($id in 'fsr','mvfg','dlss','ditto'){
    (View ('Use_'+$id)).Add_Click({param($sender,$args) Select-Generator $sender.Name.Substring(4)})
}
# Native caption hit testing keeps drag, double-click, Windows snapping and
# edge resizing. Only the custom buttons and the launcher respond to F11.
$script:fullView=$false
$script:priorState=[Windows.WindowState]::Normal
$script:frameChrome=[Windows.Shell.WindowChrome]::new()
$script:frameChrome.ResizeBorderThickness=[Windows.Thickness]::new(6)
$script:frameChrome.CaptionHeight=33
$script:frameChrome.GlassFrameThickness=[Windows.Thickness]::new(0)
$script:frameChrome.CornerRadius=[Windows.CornerRadius]::new(0)
$script:frameChrome.UseAeroCaptionButtons=$false
[Windows.Shell.WindowChrome]::SetWindowChrome($window,$script:frameChrome)
foreach($item in 'Maximize','Minimize','FullScreen','Quit'){
    [Windows.Shell.WindowChrome]::SetIsHitTestVisibleInChrome((View $item),$true)
}
function Size-ViviCanvas([double]$w,[double]$h){
    if($w -lt 1 -or $h -lt 1){return}
    # Scale the controls together while giving extra width to the pages.
    # This keeps HUD composition in 1920 x 1080 coordinates at every DPI.
    $factor=[Math]::Min($w/1090.0,$h/735.0)
    $surface=View AppSurface
    $surface.Width=[Math]::Max(1090.0,$w/$factor)
    $surface.Height=[Math]::Max(735.0,$h/$factor)
    if(!$script:fullView){$script:frameChrome.CaptionHeight=[Math]::Max(14.0,39*$factor-6)}
}
function Show-ViviWindowButtons {
    $large=$script:fullView -or $window.WindowState -eq 'Maximized'
    (View Maximize).ToolTip=if($large){'Restore window'}else{'Maximize'}
    (View MaxGlyph).Data=if($large){'M 3,3 L 3,0 12,0 12,9 9,9 M 0,3 L 9,3 9,12 0,12 Z'}else{'M 1,1 L 11,1 11,11 1,11 Z'}
    (View FullScreen).ToolTip=if($script:fullView){'Exit fullscreen   •   Esc'}else{'Fullscreen   •   F11'}
    (View FullGlyph).Data=if($script:fullView){'M 0,4 L 4,4 4,0 M 10,0 L 10,4 14,4 M 0,10 L 4,10 4,14 M 10,14 L 10,10 14,10'}else{'M 0,5 L 0,0 5,0 M 9,0 L 14,0 14,5 M 0,9 L 0,14 5,14 M 9,14 L 14,14 14,9'}
    [Windows.Automation.AutomationProperties]::SetName((View Maximize),(View Maximize).ToolTip)
    [Windows.Automation.AutomationProperties]::SetName((View FullScreen),(View FullScreen).ToolTip)
}
function Switch-ViviFullscreen {
    if(!$script:fullView){
        $script:priorState=$window.WindowState
        $script:fullView=$true
        $window.WindowState='Normal'
        [Windows.Shell.WindowChrome]::SetWindowChrome($window,$null)
        $window.WindowStyle='None'
        $window.ResizeMode='NoResize'
        $window.WindowState='Maximized'
    }else{
        $window.WindowState='Normal'
        $window.ResizeMode='CanResize'
        $window.WindowStyle='SingleBorderWindow'
        $script:fullView=$false
        [Windows.Shell.WindowChrome]::SetWindowChrome($window,$script:frameChrome)
        $window.WindowState=$script:priorState
        Size-ViviCanvas (View Viewport).ActualWidth (View Viewport).ActualHeight
    }
    Show-ViviWindowButtons
}
function Switch-ViviMaximize {
    if($script:fullView){$script:priorState=[Windows.WindowState]::Normal;Switch-ViviFullscreen;return}
    if($window.WindowState -eq 'Maximized'){$window.WindowState='Normal'}else{$window.WindowState='Maximized'}
}
function Use-ViviWindowKey([string]$key,[bool]$repeat){
    if($key -eq 'F11' -or ($key -eq 'Escape' -and $script:fullView)){
        if(!$repeat){Switch-ViviFullscreen}
        return $true
    }
    return $false
}
(View Viewport).Add_SizeChanged({param($sender,$evt) Size-ViviCanvas $evt.NewSize.Width $evt.NewSize.Height})
$window.Add_StateChanged({Show-ViviWindowButtons})
$window.Add_PreviewKeyDown({param($sender,$evt)
    if(Use-ViviWindowKey $evt.Key $evt.IsRepeat){$evt.Handled=$true}
})
(View Minimize).Add_Click({$window.WindowState='Minimized'})
(View Maximize).Add_Click({Switch-ViviMaximize})
(View FullScreen).Add_Click({Switch-ViviFullscreen})
(View Quit).Add_Click({$window.Close()})
Show-ViviWindowButtons
(View Defaults).Add_Click({$script:trial=$false;$script:options=Read-ViviStarter;Redraw-Vivi;Set-ViviDirty})
(View Apply).Add_Click({try{$null=Save-ViviChoices}catch{Show-ViviError $_}})
(View SetupLink).Add_Click({Show-ViviPage 'Setup'})
foreach($kind in 'Runtime','Title'){
    (View ('Pick'+$kind)).Add_Click({param($sender,$evt)
        if($private -or $Preview){return}
        $isRuntime=$sender.Name -eq 'PickRuntime'
        $pick=[Microsoft.Win32.OpenFileDialog]::new()
        $pick.Title=if($isRuntime){'Choose the matching VIVI runtime'}else{'Choose your own local executable'}
        $pick.Filter=if($isRuntime){'VIVI runtime|larp.exe'}else{'Local program|*.exe'}
        if($pick.ShowDialog($window)){
            try {
                Confirm-ViviLocalPath $pick.FileName
                if($isRuntime){Test-ViviFile $pick.FileName $runtimeHash;$script:runtimeFile=$pick.FileName}else{$script:titleFile=$pick.FileName}
                Set-SetupView;Redraw-Vivi;Set-ViviDirty
            }catch{Show-ViviError $_}
        }
    })
}

$guideText='Illustrative HUD at 1080p. F9 details show thermal limits. Green means clear, red means active and gray means no reading. Hover here for setup.'
$thermalTip=@'
Thermal lights in the detailed counter
CPU HTC or LIM means the processor reports a thermal limit.
CPU EXT means the signal came from outside the processor.
GPU LIM means NVIDIA reports a thermal slowdown.
Gray N/A means the sensor is missing or stale.

To enable CPU readings, open HWiNFO Sensors and click the gear.
Select Main Settings below Change Font, then General / User Interface.
Check Shared Memory Support, press OK and leave Sensors running.
The GPU light uses the installed NVIDIA driver independently.
The preview is illustrative. Live readings appear in game.
'@
(View HudHint).Text=$guideText
foreach($target in 'HudHint','Value_perf_overlay','MoreStats'){
    (View $target).ToolTip=$thermalTip
    [System.Windows.Controls.ToolTipService]::SetShowDuration((View $target),30000)
}
# Use a sample pair in the existing preview row. Only the in-game panel reads live flags.
$example=(View MoreStats).Children[2]
$example.Text='● CPU   ● GPU'
$example.Foreground='#64EB8E'
(View BackdropButton).Add_Click({
    if($Preview){return}
    try{
        $layer=View Backdrop
        if($layer.Source){
            $layer.Source=$null
            (View BackdropButton).Content='Preview over a screenshot…'
            (View HudHint).Text=$guideText
        }else{
            $pick=[Microsoft.Win32.OpenFileDialog]::new()
            $pick.Title='Choose a local 16 by 9 HUD screenshot'
            $pick.Filter='PNG or JPEG|*.png;*.jpg;*.jpeg'
            if(!$pick.ShowDialog($window)){return}
            Confirm-ViviLocalPath $pick.FileName
            if([IO.FileInfo]::new($pick.FileName).Length -gt 32MB){throw 'Choose an image smaller than 32 MiB.'}
            $stream=[IO.File]::OpenRead($pick.FileName)
            try{
                $picture=[Windows.Media.Imaging.BitmapImage]::new()
                $picture.BeginInit()
                $picture.CacheOption='OnLoad'
                $picture.DecodePixelWidth=1280
                $picture.DecodePixelHeight=720
                $picture.StreamSource=$stream
                $picture.EndInit()
                $picture.Freeze()
            }finally{$stream.Dispose()}
            $layer.Source=$picture
            (View BackdropButton).Content='Return to HUD guides'
            (View HudHint).Text='Local preview only. VIVI fits the image to 16 by 9. Check the placement visually. No copy is saved.'
        }
        Draw-Placement
    }catch{Show-ViviError $_}
})
(View SafePlace).Add_Click({
    $script:options.panel_corner='status'
    if($script:options.perf_overlay -eq '0'){$script:options.perf_overlay='mini'}
    Redraw-Vivi;Set-ViviDirty
})
(View Stage).Add_MouseLeftButtonDown({param($surface,$eventArgs)
    $null=$surface.Focus()
    $p=$eventArgs.GetPosition($surface)
    $s=View Sample
    if($s.IsMouseOver){
        $script:drag=@(($p.X-[Windows.Controls.Canvas]::GetLeft($s)),($p.Y-[Windows.Controls.Canvas]::GetTop($s)))
    }else{$script:drag=@(($s.Width/2),($s.Height/2))}
    $null=$surface.CaptureMouse()
    Place-Vivi ($p.X-$script:drag[0]) ($p.Y-$script:drag[1])
    $eventArgs.Handled=$true
})
(View Stage).Add_MouseMove({param($surface,$eventArgs)
    if(!$script:drag -or !$surface.IsMouseCaptured -or $eventArgs.LeftButton -ne 'Pressed'){return}
    $p=$eventArgs.GetPosition($surface)
    Place-Vivi ($p.X-$script:drag[0]) ($p.Y-$script:drag[1])
})
(View Stage).Add_MouseLeftButtonUp({param($surface,$eventArgs) $script:drag=$null;$surface.ReleaseMouseCapture()})
(View Stage).Add_LostMouseCapture({$script:drag=$null})
(View Stage).Add_KeyDown({param($surface,$eventArgs)
    $s=View Sample
    $x=[Windows.Controls.Canvas]::GetLeft($s); $y=[Windows.Controls.Canvas]::GetTop($s)
    $step=if([Windows.Input.Keyboard]::Modifiers -band [Windows.Input.ModifierKeys]::Shift){16}else{2}
    switch([string]$eventArgs.Key){
        Left {$x-=$step} Right {$x+=$step} Up {$y-=$step} Down {$y+=$step} default {return}
    }
    Place-Vivi $x $y
    $eventArgs.Handled=$true
})

$script:trial=$false

function Get-ViviModReport {
    $bin=Get-ViviStackFolder
    if(!$bin){throw 'Choose your runtime in Your system first.'}
    $folders=@((Join-Path (Split-Path $bin) 'mods'),(Join-Path $bin 'mods'),(Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'larp\mods'))
    $messages=@()
    $count=0
    $seen=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $items=[Collections.Generic.List[object]]::new()
    $rank=[Collections.Generic.Dictionary[string,int]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach($n in ($script:options.mod_order -split '\|')){if($n){$rank.Add($n,$rank.Count)}}
    $slot=0
    foreach($folder in $folders){
        $slot++
        Confirm-ViviLocalPath $folder
        $messages+=$folder
        $files=[Collections.Generic.List[string]]::new()
        if([IO.Directory]::Exists($folder)){
            foreach($path in [IO.Directory]::EnumerateFiles($folder)){
                if([IO.Path]::GetExtension($path) -notin '.dll','.asi'){continue}
                Confirm-ViviLocalPath $path
                if(++$count -gt 512){throw 'More than 512 local mods. Review the folders before continuing.'}
                $name=[IO.Path]::GetFileName($path)
                Assert-ViviModOrder $name
                $files.Add($name)
            }
        }
        if(!$files.Count){$messages+='    No DLL or ASI files'}
        $files.Sort([StringComparer]::Ordinal)
        $hosted=$files -contains 'vicehook.dll' -and !$seen.Contains('vicehook.dll')
        $ordered=$files|Sort-Object -Stable -Property @{Expression={if($rank.ContainsKey($_)){$rank[$_]}else{1000000}}}
        $duplicates=@()
        foreach($name in $ordered){
            $dup=!$seen.Add($name)
            $child=$hosted -and $name -like '*.asi'
            $label=if($dup){'  •  duplicate skipped'}elseif($child){'  •  managed by host'}else{''}
            $row=[pscustomobject]@{Name=$name;Slot=$slot;Path=$folder;Movable=(!$dup -and !$child);Text="[$slot]   $name$label";Duplicate=$dup}
            if($row.Movable){$items.Add($row)}else{$duplicates+=$row}
            $messages+="    $name$label"
        }
        foreach($extra in $duplicates){$items.Add($extra)}
        $messages+=''
    }
    [pscustomobject]@{Count=$count;Items=$items;Text=($messages -join [Environment]::NewLine)}
}
function Show-ViviModOrder {
    $list=View ModList
    $list.Items.Clear()
    $script:mods=$null
    try{
        $script:mods=Get-ViviModReport
        foreach($item in $script:mods.Items){
            $row=[Windows.Controls.ListBoxItem]::new()
            $row.Content=$item.Text;$row.ToolTip=$item.Path
            $null=$list.Items.Add($row)
        }
        if(!$script:mods.Count){$null=$list.Items.Add('No local mods found. Review files shows the folders.')}
        (View ModStatus).Text='Only load trusted code. Order applies inside each folder. First copy wins. Hosts manage their plugins.'
    }catch{(View ModStatus).Text=$_.Exception.Message}
    Set-ViviMoveState
}
function Test-ViviMove([int]$offset){
    $index=(View ModList).SelectedIndex
    $other=$index+$offset
    if(!$script:mods -or $index -lt 0 -or $index -ge $script:mods.Count -or $other -lt 0 -or $other -ge $script:mods.Count){return $false}
    $a=$script:mods.Items[$index];$b=$script:mods.Items[$other]
    return $a.Movable -and $b.Movable -and $a.Slot -eq $b.Slot
}
function Set-ViviMoveState {
    (View ModUp).IsEnabled=Test-ViviMove -1
    (View ModDown).IsEnabled=Test-ViviMove 1
}
function Move-ViviMod([int]$offset){
    if(!(Test-ViviMove $offset)){return}
    try{
        $index=(View ModList).SelectedIndex
        $items=$script:mods.Items.ToArray()
        $items[$index],$items[$index+$offset]=$items[$index+$offset],$items[$index]
        $order=($items|Where-Object Movable|ForEach-Object Name) -join '|'
        Assert-ViviModOrder $order
        $script:options.mod_order=$order
        Show-ViviModOrder
        (View ModList).SelectedIndex=$index+$offset
        (View ModList).ScrollIntoView((View ModList).SelectedItem)
        Set-ViviDirty
    }catch{Show-ViviError $_}
}
(View ModList).Add_SelectionChanged({Set-ViviMoveState})
(View ModUp).Add_Click({Move-ViviMod -1})
(View ModDown).Add_Click({Move-ViviMod 1})

(View ReviewMods).Add_Click({
    if($Check -or $Preview -or $script:go){return}
    try{
        Show-ViviModOrder
        $report=Get-ViviModReport
        (View ModStatus).Text="$($report.Count) candidate files across three locations. Review again after adding files."
        $null=[Windows.MessageBox]::Show($window,$report.Text,'Runtime mod folders','OK','Information')
    }catch{Show-ViviError $_}
})
function Confirm-ViviExtras {
    if($script:options.external_mods -eq 'on'){
        Show-ViviModOrder
        $report=Get-ViviModReport
        $msg="All discovered mods can run code with your permissions. Continue only if you trust every file."+[Environment]::NewLine+[Environment]::NewLine+$report.Text
        if([Windows.MessageBox]::Show($window,$msg,'Allow local mods for this session','OKCancel','Warning','Cancel') -ne 'OK'){return $false}
    }
    if($script:options.weather_fix -eq 'on'){
        if([Windows.MessageBox]::Show($window,'Experimental stuck-weather recovery can change the season in future saves. Keep a backup. Continue?','Weather recovery','OKCancel','Warning','Cancel') -ne 'OK'){return $false}
    }
    return $true
}

function Test-ViviShaderResult([string]$log){
    if(![IO.File]::Exists($log)){return $false}
    $reader=[IO.File]::OpenText($log)
    try{
        while($null -ne ($line=$reader.ReadLine())){
            if(!$line.Contains('preload done')){continue}
            $plain=$line -replace '\x1b\[[0-9;]*m',''
            if($plain -cmatch 'pipelines: preload done, leaving\b' -and $plain -cmatch '\bblobs_not_written=0\b'){return $true}
        }
        return $false
    }finally{$reader.Dispose()}
}
function Get-ViviShaderCounts([string]$log){
    $stats=@{}
    foreach($line in [IO.File]::ReadLines($log)){
        if(!$line.Contains('loaded_with_blob') -and !$line.Contains('preload done')){continue}
        $plain=$line -replace '\x1b\[[0-9;]*m',''
        foreach($m in [regex]::Matches($plain,'\b(made|loaded_with_blob|created_without_blob|manifest_skipped)=(\d+)\b')){
            $stats[$m.Groups[1].Value]=[long]$m.Groups[2].Value
        }
    }
    if($stats.Contains('loaded_with_blob') -and $stats.Contains('created_without_blob')){
        return ('{0:N0} cached   •   {1:N0} created' -f $stats.loaded_with_blob,$stats.created_without_blob)
    }
    if($stats.Contains('made')){return ('{0:N0} pipelines processed' -f $stats.made)}
    return 'Known pipelines prepared'
}
function Show-ViviPreparation {
    Show-ViviPage 'Setup'
    try{
        if($SessionFailed){throw 'Preparation stopped before completion.'}
            $result=Get-ViviFinishedSession $ReturnId $runtimeHash -Prepare
            if($result.Meta.exit_code -ne 0){throw 'Preparation stopped before completion.'}
            $log=$result.Log
        if(!(Test-ViviShaderResult $log)){throw 'The runtime did not confirm that all listed pipelines were saved.'}
        (View CacheLine).Text=Get-ViviShaderCounts $log
        Status 'Shader preparation finished' 'New scenes may still compile during play. Your saves are unchanged.'
    }catch{
        (View CacheLine).Text='Preparation incomplete'
        Status 'Could not verify preparation' $_.Exception.Message
    }
}
(View PrepareShaders).Add_Click({
    if($Preview -or $Check -or $script:go -or $script:runningCheck){return}
    try{
        if(!(Test-ViviApplied)){return}
        
        Confirm-Player
        $prompt="VIVI will use your applied settings in a separate temporary profile and exit after preparing known pipelines. The first pass can take a long time. New scenes may still compile while playing."
        if([Windows.MessageBox]::Show($window,$prompt,'Prepare shaders','OKCancel','Information','Cancel') -ne 'OK'){return}
        if(!(Test-ViviApplied)){return}
        $script:prepare=$true
        $script:go=$true
        $window.Close()
    }catch{Show-ViviError $_}
})
(View ImportSave).Add_Click({
    if($Preview -or $Check -or $script:go -or $script:runningCheck){return}
    $gate=$null
    try{
        if(!$private -and !$script:canPlay){throw 'Choose your local executable and runtime first.'}
        Add-Type -AssemblyName System.Windows.Forms
        $picker=[Windows.Forms.FolderBrowserDialog]::new()
        try{
            $picker.UseDescriptionForTitle=$true
            $picker.Description='Choose a local saves folder or its profile folder'
            $picker.ShowNewFolderButton=$false
            if($picker.ShowDialog() -ne 'OK'){return}
            $chosen=$picker.SelectedPath
        }finally{$picker.Dispose()}
            $gate=Open-ViviSettingsLock
            $handles=[Collections.Generic.List[IO.FileStream]]::new()
            try{$id=Open-ViviPortableInputs $script:runtimeFile $script:titleFile $runtimeHash $script:options $handles}
            finally{foreach($h in $handles){$h.Dispose()}}
            $destination="$player\data\$id"
            $action='This replaces your current saves for this profile. VIVI keeps a backup first. Graphics and controls stay unchanged.'
        $selection=Get-ViviSavePreview -Folder $chosen -Profile $id
        $details=@($selection.Path,'',('{0} files   /   {1:N2} MiB   /   Profile {2}' -f $selection.Count,($selection.Bytes/1MB),$id),'',$action) -join [Environment]::NewLine
        if([Windows.MessageBox]::Show($window,$details,'Import saves','OKCancel','Information','Cancel') -ne 'OK'){return}
        $receipt=Import-ViviSave -Preview $selection -ProfileRoot $destination -Profile $id
        $title='Saves imported'
        (View SetupNote).Text=$title
        Status $title 'The original folder stays intact.'
        if($receipt.Backup){
            $msg="You can restore the previous saves by importing this folder."+[Environment]::NewLine+$receipt.Backup
            $null=[Windows.MessageBox]::Show($window,$msg,$title,'OK','Information')
        }
    }catch{Show-ViviError $_}finally{if($gate){$gate.Dispose()}}
})

(View Play).Add_Click({
    if($Preview -or $Check -or $script:go -or $script:runningCheck){return}
    if(!$private -and !$script:canPlay){Show-ViviPage 'Setup';return}
    try{
        if(!(Test-ViviApplied)){return}
        Confirm-Player
        if(!(Confirm-ViviExtras)){Status 'Launch cancelled' 'No game started.';return}
        if(!(Request-ViviCompilation)){Status 'Launch cancelled' 'No game started. Your session is still available.';return}
        if(!(Test-ViviApplied)){return}
        if(!(Confirm-ViviRoom $true)){return}
        $script:go=$true
        $window.Close()
    }catch{Show-ViviError $_}
})

$script:checkWork=$null
$script:pending=$false
$script:runningCheck=$false
$script:auto=$false
$script:lastSuccess=0L
$links=@{
    Coffee='https://buymeacoffee.com/realrmars'
    PatchNotes='https://github.com/realRMars/VIVI-o7/releases'
    ReleaseNotes='https://github.com/realRMars/VIVI-o7/releases'
    BrowseIssues='https://github.com/realRMars/VIVI-o7/issues'
    FileBug='https://github.com/realRMars/VIVI-o7/issues/new?title=%5BBug%5D%20&body=What%20happened%3F%0A%0AHow%20can%20we%20reproduce%20it%3F%0A%0AVersion%2C%20GPU%2C%20driver%20and%20settings%0A%0APlease%20omit%20personal%20details%20and%20game%20data.'
    Suggest='https://github.com/realRMars/VIVI-o7/issues/new?title=%5BIdea%5D%20&body=What%20would%20you%20like%20to%20change%3F%0A%0AHow%20would%20it%20help%3F'
    PlayReport='https://github.com/realRMars/VIVI-o7/issues/new?template=play-report.md'
}
foreach($link in $links.Keys){
    (View $link).Add_Click({param($sender,$eventArgs)
        if($Preview -or $Check){return}
        try{
            $info=[Diagnostics.ProcessStartInfo]::new($links[$sender.Name])
            $info.UseShellExecute=$true
            $null=[Diagnostics.Process]::Start($info)
        }catch{Show-ViviError $_}
    })
}
if(!$private){
    $upPref=Join-Path $player 'update-policy.json'
    if(!$Preview -and [IO.File]::Exists($upPref)){
        try{
            Confirm-ViviLocalPath $upPref
            if([IO.FileInfo]::new($upPref).Length -gt 1024){throw 'Check settings size.'}
            $savedPolicy=[IO.File]::ReadAllText($upPref)|ConvertFrom-Json
            $script:lastSuccess=[long]$savedPolicy.last
            $script:auto=$savedPolicy.automatic -is [bool] -and $savedPolicy.automatic
        }catch{$script:auto=$false}
    }
}
$script:autoChoice=$script:auto
function Write-UpdateOption {
    if($private -or $Preview -or $Check){return}
    Confirm-ViviLocalPath $upPref
    $null=[IO.Directory]::CreateDirectory($player)
    $temp=Join-Path $player ([guid]::NewGuid().ToString('N')+'.tmp')
    [IO.File]::WriteAllText($temp,(@{automatic=$script:auto;last=$script:lastSuccess}|ConvertTo-Json))
    [IO.File]::Move($temp,$upPref,$true)
}
function Show-UpdateOption {
    (View AutoUpdate).IsEnabled=!$private -and !$script:runningCheck
    (View AutoUpdate).Content=if($private){'Pinned'}elseif($script:autoChoice){'On   •   Turn off'}else{'Off   •   Turn on'}
    (View UpdateMode).Text=if($private){
        'Test profiles stay on the verified build. You can check for a release here. Player installs can update automatically.'
    }else{
        'When enabled, VIVI checks GitHub at startup once per day. Signed stable releases take effect on the next launch. Saves and settings stay on this PC.'
    }
}
$script:watchUpdate=[Windows.Threading.DispatcherTimer]::new()
$script:watchUpdate.Interval=[TimeSpan]::FromMilliseconds(220)
$script:watchUpdate.Add_Tick({
    if(!$script:checkOp.IsCompleted){return}
    $script:watchUpdate.Stop()
    try{
        $results=$script:checkWork.EndInvoke($script:checkOp)
        if($script:checkWork.HadErrors){throw $script:checkWork.Streams.Error[0]}
        $out=$results[-1]
        $script:pending=$false
        $script:lastSuccess=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        if(!$private){Write-UpdateOption}
        (View UpdateLabel).Text=switch($out.State){
            'no-release' {'There is no stable release yet.'}
            'source-only' {"Release $($out.Tag) contains source only. No Windows update to install."}
            'current' {'You have the latest stable version.'}
            'installed' {
                Status 'Update installed' 'Reopen VIVI to use the new version.'
                "Version $($out.Version) verified. Reopen VIVI to use it."
            }
            'available' {
                $script:pending=!$private
                if($private){"Version $($out.Version) is available. This test stays pinned."}else{"Version $($out.Version) is available for installation."}
            }
            default {throw 'Unrecognized update response.'}
        }
    }catch{
        (View UpdateLabel).Text='Update check failed. Your current version is still available. Try again later.'
        (View UpdateLabel).ToolTip=$_.Exception.Message
    }finally{
        $script:checkWork.Dispose()
        $script:checkWork=$null
        $script:runningCheck=$false
        (View UpdateCheck).IsEnabled=$true
        (View UpdateCheck).Content=if($script:pending){'Install update'}else{'Check for updates'}
        (View Play).IsEnabled=$true
        Show-UpdateOption
    }
})
function Start-UpdateCheck([bool]$ApplyUpdate){
    if($Preview -or $Check -or $script:runningCheck){return}
    $worker={
        param($dir,$version,$key,$allowInstall,$previous,$hash,$paths)
        $ErrorActionPreference='Stop'
        foreach($k in $paths.Keys){
            if((Get-FileHash -LiteralPath (Join-Path $dir $k)).Hash -cne $paths[$k]){throw 'Check update components.'}
        }
        . "$dir\Portable.ps1"
        . "$dir\Updates.ps1"
        . "$dir\Install.ps1"
        $new=Get-ViviUpdate -Installed $version -PublicKey $key
        if($allowInstall -and $new.State -eq 'available'){
            $current=Install-ViviStable $new (Get-ViviPortableRoot) $version $key $previous $hash
            return [pscustomobject]@{State='installed';Version=$current}
        }
        return [pscustomobject]@{State=$new.State;Version=$new.Version;Tag=$new.Tag}
    }
    $script:checkWork=[PowerShell]::Create()
    try{
        $null=$script:checkWork.AddScript($worker.ToString()).AddArgument($dir).AddArgument($viviVersion).AddArgument($publicKey).AddArgument(($ApplyUpdate -and !$private)).AddArgument($script:runtimeFile).AddArgument($runtimeHash).AddArgument($componentHashes)
        $script:checkOp=$script:checkWork.BeginInvoke()
        $script:runningCheck=$true
        (View UpdateLabel).Text='Checking the official GitHub release…'
        (View UpdateCheck).Content='Checking…'
        (View UpdateCheck).IsEnabled=$false
        (View AutoUpdate).IsEnabled=$false
        (View Play).IsEnabled=$false
        $script:watchUpdate.Start()
    }catch{$script:checkWork.Dispose();$script:checkWork=$null;throw}
}
(View AutoUpdate).Add_Click({
    if($Preview -or $private -or $script:runningCheck){return}
    $script:autoChoice=!$script:autoChoice
    Show-UpdateOption
    Set-ViviDirty
})
(View UpdateCheck).Add_Click({try{Start-UpdateCheck ($script:pending -or $script:auto)}catch{Show-ViviError $_}})
$window.Add_ContentRendered({
    if(!$private -and !$AfterPlay -and !$AfterPrepare -and $script:auto -and ([DateTimeOffset]::UtcNow.ToUnixTimeSeconds()-$script:lastSuccess) -ge 86400){
        Start-UpdateCheck $true
    }
})
$window.Add_Closing({param($sender,$evt)
    if(!$Preview -and !$Check -and !$script:go -and (Get-ViviPendingCount) -gt 0){
        if([Windows.MessageBox]::Show($window,'Close and discard pending changes? Choose No to return and press Apply.','VIVI o7   •   Pending changes','YesNo','Question','No') -ne 'Yes'){
            $evt.Cancel=$true
            return
        }
    }
    if($script:runningCheck){
        $script:watchUpdate.Stop()
        $null=$script:checkWork.BeginStop($null,$null)
    }
})
Show-UpdateOption
Show-ViviApply

Set-SetupView
if(!$private -and $updateWarning){Status 'Update verification failed' 'Kept the previous version. Check Updates & help.'}
Add-ViviTerrain
if(!$private){try{Read-PlayerTiming}catch{(View LastRun).Text='Previous results unavailable'}}
Redraw-Vivi
Show-ViviPage 'Home'
if($AfterPrepare){Show-ViviPreparation}
if($AfterPlay){
    $caption=if(!$finished){'Session report unavailable'}elseif($finished.Meta.exit_code -ne 0){'Session interrupted'}else{'Session complete'}
    (View StatsHeader).Text=$caption
    if(!$script:historyShown){
        (View WelcomeTitle).Text='No verified gameplay results'
        (View WelcomeBody).Text=if(!$finished){
            'The local report could not be matched to this session. Check your files in Your system.'
        }elseif($finished.Meta.exit_code -ne 0){
            'The runtime closed with code '+$finished.Meta.exit_code+'. Review the local logs before trying again.'
        }elseif(!$history -or ![IO.File]::Exists($history) -or ![IO.FileInfo]::new($history).Length){
            'This session ended without a gameplay log. Earlier results are hidden.'
        }elseif(!$hardware.Verified){
            'The log could not confirm the active graphics adapter and driver for this session.'
        }else{
            'This session had too few usable samples for the graph. Play beyond startup to collect gameplay results.'
        }
    }
    $notice=if(!$script:canPlay){'Open Your system to check your files.'}
        elseif($syncIssue){'Check settings before playing again.'}
        elseif($merged){'In-game settings saved. Review or play again.'}
        else{'Review settings or choose Play Again.'}
    Status $caption $notice
}
if($Preview){
    if(!(Test-Path -LiteralPath $Preview -PathType Container)){throw 'A preview folder is required.'}
    $window.Width=1090; $window.Height=735
    $root=$window.Content
    $sz=[Windows.Size]::new(1090,735)
    foreach($id in $pages){
        Show-ViviPage $id
        $root.Measure($sz)
        $root.Arrange([Windows.Rect]::new($sz))
        $root.UpdateLayout()
        $bmp=[Windows.Media.Imaging.RenderTargetBitmap]::new(1090,735,96,96,[Windows.Media.PixelFormats]::Pbgra32)
        $bmp.Render($root)
        $enc=[Windows.Media.Imaging.PngBitmapEncoder]::new()
        $enc.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bmp))
        $file=[IO.File]::Open((Join-Path $Preview "$id.png"),'Create','Write')
        try{$enc.Save($file)}finally{$file.Dispose()}
    }
    (View NavHud).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    if($script:page -ne 'Hud'){throw 'Navigation did not change'}
    $before=$script:options.panel_scale
    (View Next_panel_scale).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    if($script:options.panel_scale -eq $before){throw 'Button handler did not change value'}
    (View Prev_panel_scale).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    if($script:options.panel_scale -ne $before){throw 'Button did not reverse'}
    (View Play).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    if($script:go){throw 'Play action must not be enabled in preview'}

    foreach($key in $rules.Keys){
        if($key -in 'panel_x','panel_y','mod_order','frame_generator','frame_generation'){continue}
        $v=$script:options[$key]
        $list=@($rules[$key] | Where-Object {$_ -cne 'default'})
        $base=Get-ViviDefaultValue $key $script:options.console_mode
        if((View ('Default_'+$key)).Text -notlike 'Default  *'){throw "Missing default label $key"}
        if($v -ceq 'default' -and $base -cnotin $list){
            # Unknown or out-of-list defaults (for example Custom) are
            # available only through the separate Reset action.
            Shift-ViviOption ('Next_'+$key)
            if($script:options[$key] -cnotin $list){throw "No concrete value for $key"}
            (View ('Restore_'+$key)).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
        }else{
            foreach($choice in $list){
                Shift-ViviOption ('Next_'+$key)
                if((View ('Value_'+$key)).Text -ceq 'Default'){throw "Default leaked into $key"}
            }
        }
        if($script:options[$key] -cne $v){throw "Forward cycle $key"}
    }
    $saved=$script:options.film_grain
    $script:options.film_grain='off'
    Redraw-Vivi
    (View Restore_film_grain).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    if($script:options.film_grain -cne 'default' -or (View Value_film_grain).Text -cne 'On'){throw 'Cannot restore inherited film grain'}
    foreach($expected in 'Off','On'){
        (View Next_film_grain).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
        if((View Value_film_grain).Text -cne $expected){throw 'Switch has an extra value'}
    }
    if($script:options.film_grain -cne 'default'){throw 'Toggle created an override'}
    $script:options.film_grain=$saved
    Redraw-Vivi
    Place-Vivi -45 2900
    if($script:options.panel_x -ne '0' -or $script:options.panel_y -ne '1000'){throw 'Bounds'}
    Place-Vivi 900 500
    if($script:options.panel_corner -ne 'custom' -or (View Overlap).Text -notlike 'Clear*'){throw 'Center'}
    $script:options.perf_overlay='mini'
    $script:options.panel_scale='100'
    $script:options.panel_small_detail='1'
    (View SafePlace).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
    if([Windows.Controls.Canvas]::GetTop((View Sample)) -ne 216 -or [Windows.Controls.Canvas]::GetLeft((View Sample)) -ne 1648){throw 'HUD preset'}
    Select-Generator mvfg
    Shift-ViviOption 'Prev_frame_generation'
    if($script:options.frame_generation -ne @(Get-ViviSteps 'mvfg')[-1]){throw 'MVFG cap'}
    Select-Generator fsr
    if($script:options.frame_generation -ne 'off'){throw 'Generator must not enable itself'}
    if($script:go){throw 'Cannot launch from preview'}
    $script:options.upscaler_mode='performance';Redraw-Vivi
    $initial=(View PixelBar).Width
    $script:options.upscaler_mode='quality';Redraw-Vivi
    if((View PixelBar).Width -le $initial){throw 'Meter failed to update'}
    [IO.File]::WriteAllText((Join-Path $Preview 'checks.json'),(@{pages=$pages;hardware=$hardware;cache=$cacheState;private=$private;ran=$script:go;last=(View realFps).Text}|ConvertTo-Json -Depth 7))
    return
}
$desktop=[Windows.SystemParameters]::WorkArea
$ratio=[Math]::Min(1.0,[Math]::Min(($desktop.Width-8)/1090.0,($desktop.Height-12)/735.0))
$window.MinWidth=[math]::Min(740.0,1090*$ratio)
$window.MinHeight=[math]::Min(480.0,735*$ratio)
$window.Width=1090*$ratio
$window.Height=735*$ratio
$null=$window.ShowDialog()
if($script:go){
    Confirm-Player
    $window.Content=$null
    $selected=$script:appliedDigest
    Test-ViviFile $profileFile $selected
    if(!$private){Test-ViviFile $localPaths $script:appliedPaths}
    if($script:prepare){
        $params=Get-PlayerArgs; Start-ViviPortable @params -ExpectedSettings $selected -Prepare
        return
    }
    $params=Get-PlayerArgs
    Start-ViviPortable @params -ExpectedSettings $selected
}
