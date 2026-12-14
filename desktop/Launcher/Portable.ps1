#requires -Version 7.2
# Optional personal play. Nothing in this file reads a lab session or a numbered run.
# The entry point supplies a trusted release hash, never a hash taken from the selected file.
function Get-ViviPortableRoot {
    $base=[Environment]::GetFolderPath('LocalApplicationData')
    if(!$base){throw 'Windows could not locate your local application data.'}
    return [IO.Path]::Combine($base,'VIVI o7 Preview','Player')
}
function Confirm-ViviLocalPath([string]$Path){
    if($Path -notmatch '\A[A-Za-z]:\\[^:*?"<>|\x00-\x1f]+\z' -or
       [IO.Path]::GetFullPath($Path) -ine $Path -or
       [IO.DriveInfo]::new($Path.Substring(0,3)).DriveType -notin 'Fixed','Removable'){
        throw 'Choose a file on a local drive using its full path.'
    }
    for($p=$Path;$p.Length -gt 3;$p=[IO.Path]::GetDirectoryName($p)){
        if([IO.File]::Exists($p) -or [IO.Directory]::Exists($p)){
            if([IO.File]::GetAttributes($p) -band [IO.FileAttributes]::ReparsePoint){
                throw 'Use a local folder without links or junctions.'
            }
        }
    }
}
function Get-ViviPortableLog {
    $dir=[IO.Path]::Combine((Get-ViviPortableRoot),'logs')
    Confirm-ViviLocalPath $dir
    if(![IO.Directory]::Exists($dir)){return $null}
    $item=Get-ChildItem -LiteralPath $dir -File -Filter '*.log' |
        Where-Object { !$_.LinkType -and $_.Name -match '^\d{8}-\d{9}-[a-f0-9]{32}\.log$' -and $_.Length -gt 0 } |
        Sort-Object Name -Descending | Select-Object -First 1
    if($item){return $item.FullName}
    return $null
}
# The tray hands back one basename only after the full runtime job retires.
# A short or failed session must never inherit the previous session's graph.
function Get-ViviFinishedSession([string]$Id,[string]$RuntimeHash,[switch]$Prepare){
    if($Id -cnotmatch '\A[0-9]{8}-[0-9]{9}-[0-9a-f]{32}\z'){throw 'Invalid return identifier.'}
    $bucket=if($Prepare){'preparation'}else{'logs'}
    $base=Join-Path (Get-ViviPortableRoot) "$bucket\$Id"
    $record="$base.json"
    Confirm-ViviLocalPath $record
    Confirm-ViviLocalPath "$base.log"
    if(![IO.File]::Exists($record) -or [IO.FileInfo]::new($record).Length -gt 256KB){throw 'Missing session result.'}
    $meta=[IO.File]::ReadAllText($record)|ConvertFrom-Json -AsHashtable
    if(($Prepare -and ($meta.prepare -isnot [bool] -or !$meta.prepare)) -or
       (!$Prepare -and $meta.prepare)){throw 'Unexpected session type.'}
    if($meta.retired -isnot [bool] -or !$meta.retired -or $meta.process_id -le 0 -or
       !$meta.Contains('exit_code') -or $null -eq $meta.exit_code -or
       $meta.started_utc -cne $Id.Substring(0,18) -or $meta.job -cne ('Local\VIVI-o7-'+$Id.Substring(19)) -or
       $meta.runtime_sha256 -cne $RuntimeHash -or $meta.profile -cnotmatch '\A[0-9A-F]{8}\z'){
        throw 'This result does not match the completed session.'
    }
    [pscustomobject]@{Meta=$meta;Log="$base.log"}
}

function Open-ViviSettingsLock {
    $root=Get-ViviPortableRoot
    Confirm-ViviLocalPath "$root\play.lock"
    Confirm-ViviLocalPath "$root\active.json"
    $null=[IO.Directory]::CreateDirectory($root)
    try{$lock=[IO.File]::Open("$root\play.lock",'OpenOrCreate','ReadWrite','None')}
    catch{throw 'Finish the active VIVI session before saving settings.'}
    try{
        if([IO.File]::Exists("$root\active.json") -or $lock.Length -ne 0){throw 'Another session is starting or needs review.'}
        return $lock
    }catch{$lock.Dispose();throw}
}

# Only merge controls that the launcher knows. A fresh launch, manual edit,
# changed profile or replaced INI wins over a delayed return from the tray.
function Sync-ViviFinishedSettings([Collections.IDictionary]$Meta){
    if($Meta.prepare -or !$Meta.retired -or $Meta.exit_code -ne 0){return $false}
    if(!$Meta.end_picture -or !$Meta.end_menu){return $false}
    if($Meta.end_picture -ceq $Meta.picture_sha256 -and $Meta.end_menu -ceq $Meta.menu_sha256){return $false}
    if($Meta.profile -cnotmatch '\A[0-9A-F]{8}\z'){throw 'Invalid local profile.'}
    $root=Get-ViviPortableRoot
    $folder=Join-Path $root ('data\'+$Meta.profile)
    $prefs=Join-Path $root 'Preferences.json'
    $locations=Join-Path $root 'Locations.json'
    $held=[Collections.Generic.List[IO.FileStream]]::new()
    try{
        $held.Add((Open-ViviSettingsLock))
        Confirm-ViviLocalPath $prefs
        if(![IO.File]::Exists($prefs) -or [IO.FileInfo]::new($prefs).Length -gt 65536 -or
           (Get-FileHash -LiteralPath $prefs).Hash -cne $Meta.settings_sha256){return $false}
        foreach($item in @(
            @{path=$locations;digest=$Meta.locations_sha256}
            @{path="$folder\settings.ini";digest=$Meta.end_picture}
            @{path="$folder\menu_style.ini";digest=$Meta.end_menu}
        )){
            $handle=Open-ViviPortableFile $item.path $held
            if(!$handle.Length -or $handle.Length -gt 512KB -or
               [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($handle)) -cne $item.digest){return $false}
        }
        $original=Get-ViviPreferences $prefs
        $saved=Get-ViviEndSettings $folder $original
        # Both are startup overrides selected in VIVI. An imported title
        # profile or a similarly named INI field cannot switch the next run.
        $saved.console_mode=$original.console_mode
        $saved.output_mode=$original.output_mode
        if(!(($saved.Keys|Where-Object {$saved[$_] -cne $original[$_]}))){return $false}
        if((Get-FileHash -LiteralPath $prefs).Hash -cne $Meta.settings_sha256){return $false}
        Set-ViviPreferences $prefs $saved
        return $true
    }finally{foreach($file in $held){$file.Dispose()}}
}

function Open-ViviPortableFile([string]$Path,$Handles){
    Confirm-ViviLocalPath $Path
    if(![IO.File]::Exists($Path)){throw "Missing local file $Path"}
    $file=[IO.File]::Open($Path,'Open','Read','Read')
    $Handles.Add($file)
    return $file
}
function Confirm-ViviExecutable([IO.FileStream]$File){
    $reader=[IO.BinaryReader]::new($File,[Text.Encoding]::UTF8,$true)
    try {
        if($File.Length -lt 128 -or $reader.ReadUInt16() -ne 0x5A4D){throw 'Choose a Windows executable.'}
        $File.Position=60
        $offset=$reader.ReadUInt32()
        if($offset -lt 64 -or $offset -gt $File.Length-26){throw 'Invalid executable header.'}
        $File.Position=$offset
        if($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664){
            throw 'Choose a 64-bit x86 executable for Windows.'
        }
        $File.Position=$offset+22
        if(($reader.ReadUInt16() -band 0x2002) -ne 2 -or $reader.ReadUInt16() -ne 0x20b){
            throw 'Choose an x64 program file.'
        }
    } finally { $reader.Dispose();$File.Position=0 }
}
function Open-ViviPortableInputs($Runtime,$Title,$Hash,$Choices,$Handles,[switch]$Prepare){
    Confirm-ViviPreferences $Choices
    if($Choices.console_mode -isnot [string] -or $Choices.console_mode -cnotin 'series-s','series-x' -or
       $Choices.output_mode -isnot [string] -or $Choices.output_mode -cnotin '1080p','1440p','2160p'){
        throw 'Choose Series S or Series X and a supported 16:9 output size.'
    }
    if(!$IsWindows -or ![Environment]::Is64BitProcess){throw 'Use 64-bit PowerShell 7.2 or newer on Windows.'}
    if($Hash -notmatch '\A[0-9a-f]{64}\z'){throw 'Missing verified VIVI runtime fingerprint.'}
    if([IO.Path]::GetFileName($Runtime) -ine 'larp.exe'){throw 'Select the VIVI build of larp.exe.'}
    if([IO.Path]::GetExtension($Title) -ine '.exe' -or $Runtime -ieq $Title){
        throw 'Select your own title executable, separate from the renderer.'
    }
    $program=Open-ViviPortableFile $Runtime $Handles
    if([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($program)) -ine $Hash){
        throw 'This larp.exe does not match the verified VIVI build. Choose its matching runtime.'
    }
    $program.Position=0
    Confirm-ViviExecutable $program
    $game=Open-ViviPortableFile $Title $Handles
    Confirm-ViviExecutable $game
    $manifest=Open-ViviPortableFile ([IO.Path]::Combine([IO.Path]::GetDirectoryName($Title),'MicrosoftGame.config')) $Handles
    if($manifest.Length -gt 2MB){throw 'The local title manifest is too large.'}
    $xmlOptions=[Xml.XmlReaderSettings]::new()
    $xmlOptions.DtdProcessing='Prohibit'
    $xmlOptions.XmlResolver=$null
    $reader=[Xml.XmlReader]::Create($manifest,$xmlOptions)
    try {
        $xml=[Xml.XmlDocument]::new()
        $xml.XmlResolver=$null
        $xml.Load($reader)
    } finally { $reader.Dispose() }
    $ids=$xml.SelectNodes('/*[name()="Game"]/*[name()="TitleId"]')
    if($ids.Count -ne 1 -or $ids[0].InnerText.Trim() -notmatch '\A[0-9A-Fa-f]{1,8}\z'){
        throw 'MicrosoftGame.config must contain a single valid title ID.'
    }
    $id=$ids[0].InnerText.Trim().PadLeft(8,'0').ToUpperInvariant()
    if($id -eq '00000000'){throw 'The selected title has no valid storage ID.'}
    $bin=[IO.Path]::GetDirectoryName($Runtime)
    $map=Join-Path $PSScriptRoot 'RuntimeFiles.txt'
    if((Get-FileHash -LiteralPath $map).Hash -cne '5C70E25EEF4B119635B1C85DBB46D4ECEB0E83BA3A9904C8D683A5218B3AA631'){throw 'Verify the VIVI installation manifest.'}
    foreach($row in Get-ViviInventory $map){
        $file=Join-Path $bin $row.Name
        Confirm-ViviLocalPath $file
        if(![IO.File]::Exists($file) -or [IO.FileInfo]::new($file).Length -ne $row.Size -or
           (Get-FileHash -LiteralPath $file).Hash -cne $row.Hash){throw "Verify $($row.Name) with the VIVI setup wizard."}
    }
    $needs=@()
    if($Choices.upscaler -eq 'dlss'){$needs+='dlss\nvngx_dlss.dll'}
    if($Choices.upscaler -eq 'fsr'){$needs+='fsr\amd_fidelityfx_upscaler_dx12.dll'}
    if($Choices.frame_generation -ne 'off'){
        if($Choices.frame_generator -in 'fsr','ditto' -and $Choices.frame_generation -ne '2x'){
            throw 'FSR and DittoSR frame generation support 2x. Change the multiplier or turn generation off.'
        }
        switch($Choices.frame_generator){
            'dlss'  {$needs+='dlss\nvngx_dlssg.dll'}
            'ditto' {$needs+='dittosr\amd_fidelityfx_dx12.dll'}
            'fsr'   {$needs+='fsr\amd_fidelityfx_framegeneration_dx12.dll'}
            'mvfg'  {} # Internal generator.
        }
    }
    if($needs -like 'fsr\*'){$needs+='fsr\amd_fidelityfx_loader_dx12.dll'}
    foreach($dll in $needs){
        $target=[IO.Path]::Combine($bin,$dll)
        if($dll.StartsWith('dlss\')){
            $sibling=[IO.Path]::Combine($bin,[IO.Path]::GetFileName($dll))
            if([IO.File]::Exists($sibling)){$target=$sibling}
        }
        Confirm-ViviLocalPath $target
        if(![IO.File]::Exists($target)){throw "The selected graphics options require $dll beside larp.exe. Choose another option or use the matching provider files."}
        $provider=Open-ViviPortableFile $target $Handles
        if(!$provider.Length){throw "The selected provider file $dll is empty."}
    }
    if($Choices.frame_generation -ne 'off' -and $Choices.frame_generator -eq 'ditto'){
        # DittoSR can be present with generation switched off in its own file.
        # Read the switch in place without changing another project's settings.
        $ini=Open-ViviPortableFile "$bin\dittosr\dittosr.ini" $Handles
        if($ini.Length -gt 512KB -or [IO.File]::ReadAllText($ini.Name) -notmatch '(?im)^\s*frame_gen\s*=\s*1\s*(?:[#;].*)?$'){
            throw 'DittoSR needs frame_gen=1 in dittosr\dittosr.ini. Select another generator or turn generation off.'
        }
    }
    $root=Get-ViviPortableRoot
    $dirs=if($Prepare){'cache','preparation','play.lock','active.json'}else{'cache','logs',"data\$id",'play.lock','active.json'}
    foreach($name in $dirs){
        Confirm-ViviLocalPath ([IO.Path]::Combine($root,$name))
    }
    if([IO.File]::Exists("$root\active.json")){
        throw "Another session is running or ended unexpectedly. Check $root\active.json before starting again."
    }
    return $id
}
function Test-ViviPortable([string]$Runtime,[string]$Title,[string]$Hash,[Collections.IDictionary]$Choices,[switch]$Prepare){
    $handles=[Collections.Generic.List[IO.FileStream]]::new()
    try {
        $null=Open-ViviPortableInputs $Runtime $Title $Hash $Choices $handles -Prepare:$Prepare
        return $true
    } finally { foreach($h in $handles){$h.Dispose()} }
}
# Only replace keys controlled by this launcher. F10 can add other settings and
# new sections. Saves are separate and are never read or copied by the launcher.
function Set-ViviPortableIni([string]$Path,[string]$Text,[switch]$Picture){
    Confirm-ViviLocalPath $Path
    $old=''
    if([IO.File]::Exists($Path)){
        if([IO.FileInfo]::new($Path).Length -gt 512KB){throw "Review the unusually large settings file $Path."}
        $old=[IO.File]::ReadAllText($Path)
    }
    $owned=@{}
    foreach($line in $Text -split '\r?\n'){
        if($line -match '^\s*([a-z_]+)\s*='){$owned[$Matches[1]]=$true}
    }
    if($Picture){
        # A default-selection reset removes the previous explicit override.
        foreach($name in 'frame_generator','upscaler_sharpening','texture_detail','vignette','film_grain','lens_flares','motion_blur','exposure','gamma','motion_blur_scale','directional_shadow_quality','local_shadow_quality','lighting_quality','global_illumination_quality','reflection_quality','mirror_quality','particle_quality','water_quality','volumetrics_quality','weather_fix'){
            $owned[$name]=$true
        }
    }
    $rest=foreach($line in ($old -split '\r?\n')){
        if($Picture -and $line -match '^\s*\[picture\]\s*$'){continue}
        if($line -match '^\s*([a-z_]+)\s*=' -and $owned.ContainsKey($Matches[1])){continue}
        $line
    }
    $new=$Text.TrimEnd()+[Environment]::NewLine
    if($rest){$new+=($rest -join [Environment]::NewLine).TrimEnd()+[Environment]::NewLine}
    if($new -ceq $old){return}
    $tmp=$Path+'.'+[guid]::NewGuid().ToString('N')+'.tmp'
    $stream=[IO.File]::Open($tmp,'CreateNew','Write','None')
    try {$stream.Write([Text.Encoding]::UTF8.GetBytes($new));$stream.Flush($true)}
    finally {$stream.Dispose()}
    [IO.File]::Move($tmp,$Path,$true)
}

# Only the verified desktop host can consume this one-shot session plan.
function Start-ViviPortable([string]$Runtime,[string]$Title,[string]$Hash,[Collections.IDictionary]$Choices,[string]$ExpectedSettings,[switch]$Prepare){
    $ErrorActionPreference='Stop'
    $handles=[Collections.Generic.List[IO.FileStream]]::new()
    try {
        $root=Get-ViviPortableRoot
        $id=Open-ViviPortableInputs $Runtime $Title $Hash $Choices $handles -Prepare:$Prepare
        $null=[IO.Directory]::CreateDirectory($root)
        try {$lock=[IO.File]::Open("$root\play.lock",'OpenOrCreate','ReadWrite','None');$handles.Add($lock)}
        catch {throw 'VIVI could not lock this player profile. Close any other play session first.'}
        $claim="$root\active.json"
        if([IO.File]::Exists($claim)){throw 'Another VIVI session needs to finish before the next launch.'}
        foreach($name in 'Preferences.json','Locations.json'){
            $inputFile=Open-ViviPortableFile "$root\$name" $handles
            if($inputFile.Length -gt $(if($name -eq 'Preferences.json'){65536}else{8192})){throw 'Check your saved profile.'}
        }
        if((Get-FileHash -LiteralPath "$root\Preferences.json").Hash -cne $ExpectedSettings){throw 'The saved profile changed.'}
        $saved=Get-ViviPreferences "$root\Preferences.json"
        foreach($name in $Choices.Keys){if($Choices[$name] -cne $saved[$name]){throw 'The selected settings changed.'}}
        $paths=[IO.File]::ReadAllText("$root\Locations.json")|ConvertFrom-Json
        if($paths.runtime -cne $Runtime -or $paths.title -cne $Title){throw 'The selected file paths changed.'}
        $nonce=[guid]::NewGuid().ToString('N')
        if($Prepare){
            # Build fresh INIs from the selected options. Never open or copy
            # the regular title profile, saves or existing menu files here.
            $logs="$root\preparation"
            $scratch="$logs\profiles\$nonce"
            Confirm-ViviLocalPath $scratch
            if([IO.Directory]::Exists($scratch) -or [IO.File]::Exists($scratch)){throw 'Preparation folder already exists.'}
            $profile="$scratch\$id"
        }else{
            $logs="$root\logs"
            $profile="$root\data\$id"
        }
        foreach($dir in $logs,"$root\cache",$profile){
            Confirm-ViviLocalPath $dir
            $null=[IO.Directory]::CreateDirectory($dir)
            Confirm-ViviLocalPath $dir
        }
        if($Prepare -and [IO.Directory]::GetFileSystemEntries($profile).Length){throw 'Preparation needs an empty profile.'}
        $seed=@'
[picture]
upscaler = dlss
upscaler_mode = performance
frame_generation = off
frame_rate = 60
'@
        $plan=New-ViviPlan $Choices $seed
        Set-ViviPortableIni "$profile\settings.ini" $plan.Picture -Picture
        Set-ViviPortableIni "$profile\menu_style.ini" $plan.Menu
        $payload=[ordered]@{
            nonce=$nonce
            settings=$ExpectedSettings
            locations=(Get-FileHash -LiteralPath "$root\Locations.json").Hash
            title=(Get-FileHash -LiteralPath $Title).Hash
            manifest=(Get-FileHash -LiteralPath (Join-Path (Split-Path -LiteralPath $Title) 'MicrosoftGame.config')).Hash
            picture=(Get-FileHash -LiteralPath "$profile\settings.ini").Hash
            menu=(Get-FileHash -LiteralPath "$profile\menu_style.ini").Hash
        }
        if($Choices.frame_generation -ne 'off' -and $Choices.frame_generator -eq 'ditto'){
            $bin=[IO.Path]::GetDirectoryName($Runtime)
            $payload.ditto=(Get-FileHash -LiteralPath "$bin\dittosr\amd_fidelityfx_dx12.dll").Hash
            $payload.dittoIni=(Get-FileHash -LiteralPath "$bin\dittosr\dittosr.ini").Hash
        }
        if($Prepare){$payload.prepare='1'}
        $planBytes=[Text.Encoding]::UTF8.GetBytes(($payload|ConvertTo-Json -Compress))
        # A second Play supersedes an unclaimed handoff. The desktop host
        # checks and consumes these bytes while holding the same lock.
        $ticket=[Security.Cryptography.SHA256]::HashData($planBytes)
        if($lock.Length -notin 0,32){throw 'Check the player lock before continuing.'}
        $lock.Write($ticket,0,$ticket.Length)
        $lock.Flush($true)
        $prefix=if($Prepare){'VIVI-PREPARE '}else{'VIVI-PLAYER '}
        [Console]::Out.WriteLine($prefix+[Convert]::ToBase64String($planBytes))
    } finally {foreach($h in $handles){$h.Dispose()}}
}
