#requires -Version 7.2
# The launcher and the offline runner both validate the same allowlist.
function Get-ViviAdvancedKeys { @('pom_quality','decal_quality','subsurface_scatter_quality','alpha_transmission','tessellation','deepsurface_quality','fur_display_quality','hair_simulation_quality','hair_gpu_memory_budget','shadow_soft_shadows','shadow_alpha_shadow_quality','shadow_grass_shadows','directional_screen_space_shadow_quality','world_height_shadow_quality','shadow_alpha_tinted_shadows','shadow_long_shadows','shadow_particle_shadows','rt_directional_shadows','rt_local_shadows','bvh_quality','ssro_sample_count','tree_quality','tree_tessellation_enabled','imposter_quality','grass_lod','object_detail_distance','texture_streaming_quality','people_texture_limit','people_props_texture_limit','vehicle_texture_limit','weapon_texture_limit','map_msaa','timecycle_quality','volumetrics_lighting_quality','volumetrics_raymarch_resolution_unclamped','water_lighting_quality','water_reflection_res_x','water_reflection_res_y','water_reflection_ssr','water_simulation_quality','water_surface_wave_sim_quality','water_tessellation_quality') }
function Get-ViviVisualKeys { @('exposure','gamma','motion_blur_scale','directional_shadow_quality','local_shadow_quality','lighting_quality','global_illumination_quality','reflection_quality','mirror_quality','particle_quality','water_quality','volumetrics_quality') + @(Get-ViviAdvancedKeys) }
function Assert-ViviModOrder($text){
    if($text -isnot [string] -or $text.Length -gt 16000){throw 'Invalid mod order length.'}
    if(!$text.Length){return}
    $seen=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach($part in $text.Split('|')){
        if($part.Length -gt 200 -or $part -match '[^\x20-\x7E]|[\\/:*?"<>]' -or $part -notmatch '\A.+\.(dll|asi)\z' -or !$seen.Add($part) -or $seen.Count -gt 512){throw 'Mod order needs unique local DLL or ASI file names in ASCII.'}
    }
}
function Get-ViviOptions {
    [ordered]@{
        exposure=@('default','0.0','+0.25','+0.5','+0.75','+1.0','+1.5','+2.0','-2.0','-1.5','-1.0','-0.75','-0.5','-0.25')
        gamma=@('default')+@(15..30|ForEach-Object {[string]$_})+@(0..14|ForEach-Object {[string]$_})
        motion_blur_scale=@('default','0.25','0.5','0.75','1','1.5','2')
        directional_shadow_quality=@('default','low','medium','high','ultra')
        local_shadow_quality=@('default','low','medium','high','ultra')
        lighting_quality=@('default','low','medium','high','ultra')
        global_illumination_quality=@('default','low','medium','high','ultra')
        reflection_quality=@('default','low','medium','high','ultra')
        mirror_quality=@('default','low','medium','high','ultra')
        particle_quality=@('default','low','medium','high','ultra')
        water_quality=@('default','low','medium','high','ultra')
        volumetrics_quality=@('default','low','medium','high','ultra')
        pom_quality=@('default','low','medium','high','ultra')
        decal_quality=@('default','low','medium','high','ultra')
        subsurface_scatter_quality=@('default','low','medium','high','ultra')
        alpha_transmission=@('default','low','medium','high','ultra')
        tessellation=@('default','low','medium','high','ultra')
        deepsurface_quality=@('default','low','medium','high','ultra')
        fur_display_quality=@('default','low','medium','high','ultra')
        hair_simulation_quality=@('default','low','medium','high','ultra')
        hair_gpu_memory_budget=@('default','low','medium','high','ultra')
        shadow_soft_shadows=@('default','low','medium','high','ultra')
        shadow_alpha_shadow_quality=@('default','low','medium','high','ultra')
        shadow_grass_shadows=@('default','low','medium','high','ultra')
        directional_screen_space_shadow_quality=@('default','0','1','2','3')
        world_height_shadow_quality=@('default','0','1','2','3')
        shadow_alpha_tinted_shadows=@('default','off','on')
        shadow_long_shadows=@('default','off','on')
        shadow_particle_shadows=@('default','off','on')
        rt_directional_shadows=@('default','low','medium','high','ultra')
        rt_local_shadows=@('default','low','medium','high','ultra')
        bvh_quality=@('default','low','medium','high','ultra')
        ssro_sample_count=@('default','1','2','4','8')
        tree_quality=@('default','low','medium','high','ultra')
        tree_tessellation_enabled=@('default','off','on')
        imposter_quality=@('default','low','medium','high','ultra')
        grass_lod=@('default','0.25','0.5','0.75','1','1.5','2','4')
        object_detail_distance=@('default','0.25','0.5','0.75','1','1.5','2','4')
        texture_streaming_quality=@('default','low','medium','high','ultra')
        people_texture_limit=@('default','low','medium','high','ultra')
        people_props_texture_limit=@('default','low','medium','high','ultra')
        vehicle_texture_limit=@('default','low','medium','high','ultra')
        weapon_texture_limit=@('default','low','medium','high','ultra')
        map_msaa=@('default','off','on')
        timecycle_quality=@('default','low','medium','high','ultra')
        volumetrics_lighting_quality=@('default','low','medium','high','ultra')
        volumetrics_raymarch_resolution_unclamped=@('default','off','on')
        water_lighting_quality=@('default','low','medium','high','ultra')
        water_reflection_res_x=@('default','256','512','1024','2048')
        water_reflection_res_y=@('default','128','256','512','1024')
        water_reflection_ssr=@('default','off','on')
        water_simulation_quality=@('default','low','medium','high','ultra')
        water_surface_wave_sim_quality=@('default','low','medium','high','ultra')
        water_tessellation_quality=@('default','low','medium','high','ultra')
        mod_order=@('')
        external_mods=@('off','on')
        weather_fix=@('default','on','off')
        style=@('new','classic')
        console_mode=@('series-s','series-x')
        output_mode=@('1080p','1440p','2160p')
        upscaler=@('dlss','fsr')
        frame_generator=@('fsr','mvfg','dlss','ditto')
        frame_generation=@('off','2x','3x','4x','5x','6x')
        panel_x=@('990')
        panel_y=@('213')
        display_mode=@('borderless','windowed')
        stream_pool=@('auto','3977')
        frame_rate=@('60','75','90','120','144','165','240','uncapped','30','40')
        upscaler_mode=@('performance','balanced','quality','ultra quality','native','ultra performance')
        upscaler_sharpening=@('default','off','0.1','0.2','0.3','0.4','0.5','0.6','0.7','0.8','0.9','1')
        texture_detail=@('default','full','1 level down','2 levels down')
        film_grain=@('default','off','on')
        vignette=@('default','off','on')
        lens_flares=@('default','off','on')
        motion_blur=@('default','off','on')
        dry_gain=@('5','6','7','8','9','10','11','12','-12','-9','-6','-3','0','1','2','3','4')
        dry_peaks=@('off','on')
        dry_mute=@('off','on')
        perf_overlay=@('mini','1','0')
        panel_corner=@('status','custom','bottom-right','bottom-left','top-left','top-right')
        panel_scale=@('100','110','120','130','140','150','50','60','70','80','90')
        panel_small_detail=@('1','0')
        panel_opacity=@('50','75','100','0','25')
        ds_trigger_strength=@('strong','medium','weak','off')
        ds_lightbar=@('dynamic','off','blue','red','amber','magenta','white')
        haptics_gain=@('8','10','12','14','0','4','6')
    }
}
function Get-ViviDefaults {
    $rules=Get-ViviOptions
    $result=[ordered]@{}
    foreach($key in $rules.Keys){$result[$key]=$rules[$key][0]}
    return $result
}
function Confirm-ViviPreferences([Collections.IDictionary]$Choices){
    $rules=Get-ViviOptions
    if(!$Choices -or $Choices.Count -ne $rules.Count){throw 'Incomplete VIVI profile.'}
    foreach($key in $rules.Keys){
        if($key -eq 'mod_order'){Assert-ViviModOrder $Choices[$key];continue}
        if($key -in 'panel_x','panel_y'){
            if($Choices[$key] -isnot [string] -or $Choices[$key] -cnotmatch '\A(?:0|[1-9][0-9]{0,2}|1000)\z'){throw "Invalid HUD coordinate $key"}
            continue
        }
        if($Choices[$key] -isnot [string] -or $rules[$key] -cnotcontains $Choices[$key]){throw "Unsupported value for $key."}
    }
}
function Get-ViviPreferences([string]$File){
    if (![IO.File]::Exists($File)){return Get-ViviDefaults}
    $item=Get-Item -LiteralPath $File -Force
    if ($item.LinkType -or $item.Length -gt 65536){throw 'Invalid profile file.'}
    $result=[IO.File]::ReadAllText($File)|ConvertFrom-Json -AsHashtable
    if(!$result.Contains('stream_pool')){$result.stream_pool='auto'}
    # Upgrade only a complete profile from the first launcher.
    $added=@('panel_x','panel_y','frame_generator','frame_generation','upscaler')
    $d=Get-ViviDefaults
    # Earlier profiles have neither audio toggle. Reject partially saved pairs.
    if(!$result.Contains('dry_peaks') -and !$result.Contains('dry_mute')){
        $result.dry_peaks=$d.dry_peaks
        $result.dry_mute=$d.dry_mute
    }
    if(!$result.Contains('external_mods') -and !$result.Contains('weather_fix') -and !$result.Contains('mod_order')){
        $result.external_mods='off';$result.mod_order='';$result.weather_fix='default'
    }
    $visuals=Get-ViviVisualKeys
    if(!$result.Contains('style') -and !($visuals|Where-Object {$result.Contains($_)})){
        $result.style='new'
        foreach($key in $visuals){$result[$key]='default'}
    }
    if(!$result.Contains('console_mode') -and !$result.Contains('output_mode')){
        $result.console_mode=$d.console_mode
        $result.output_mode=$d.output_mode
    }
    # Older profiles have none of these fields. A partial group is invalid.
    $advanced=Get-ViviAdvancedKeys
    if(!($advanced|Where-Object {$result.Contains($_)})){
        foreach($k in $advanced){$result[$k]='default'}
    }
    if($result.Count -eq $d.Count-$added.Count -and !($added|Where-Object {$result.Contains($_)})){
        foreach($key in $added){$result[$key]=$d[$key]}
    }
    Confirm-ViviPreferences $result
    return $result
}
function Set-ViviPreferences([string]$File,[Collections.IDictionary]$Choices){
    Confirm-ViviPreferences $Choices
    $tmp=$File+'.'+[guid]::NewGuid().ToString('N')+'.tmp'
    [IO.File]::WriteAllText($tmp,($Choices|ConvertTo-Json),[Text.UTF8Encoding]::new($false))
    $null=Get-ViviPreferences $tmp
    [IO.File]::Move($tmp,$File,$true)
}
function New-ViviPlan([Collections.IDictionary]$Choices,[string]$Original){
    Confirm-ViviPreferences $Choices
    $menu=@("style = $($Choices.style)")
    foreach($k in 'display_mode','dry_gain','dry_peaks','dry_mute','perf_overlay','panel_corner','panel_scale','panel_small_detail','panel_opacity','ds_trigger_strength','ds_lightbar','haptics_gain'){
        $menu+="$k = $($Choices[$k])"
    }
    $picture=$Original
    # The INI seeds both live controls. Picking a provider alone leaves FG off.
    $fields=@('upscaler','frame_generation','frame_generator')
    foreach($k in $fields){
        $pat="(?m)^[ \t]*$k[ \t]*=[^\r\n]*"
        $count=[regex]::Matches($picture,$pat).Count
        if($count -gt 1){throw "Duplicate $k in picture profile"}
        if($count){$picture=[regex]::Replace($picture,$pat,"$k = $($Choices[$k])")}
        else{$picture=$picture.TrimEnd()+[Environment]::NewLine+"$k = $($Choices[$k])"+[Environment]::NewLine}
    }
    foreach($k in 'frame_rate','upscaler_mode'){
        $pat="(?m)^$k = [^\r\n]+"
        if([regex]::Matches($picture,$pat).Count -ne 1){throw "Missing or duplicate picture value for $k"}
        $picture=[regex]::Replace($picture,$pat,"$k = $($Choices[$k])")
    }
    foreach($k in 'upscaler_sharpening','texture_detail','vignette','film_grain','lens_flares','motion_blur','exposure','gamma','motion_blur_scale','weather_fix'){
        if($Choices[$k] -ceq 'default'){continue}
        if ($picture -match "(?m)^$k\s*="){throw "Unexpected existing $k in this run"}
        $picture=$picture.TrimEnd()+"`r`n$k = $($Choices[$k])`r`n"
    }
    $untested=@()
    foreach($k in (Get-ViviVisualKeys|Select-Object -Skip 3)){
        if($Choices[$k] -cne 'default'){$untested+="$k = $($Choices[$k])"}
    }
    if($untested.Count){
        $picture=$picture.TrimEnd()+[Environment]::NewLine+'[untested]'+[Environment]::NewLine+($untested -join [Environment]::NewLine)+[Environment]::NewLine
    }
    $ratio=@{'performance'=0.5;'quality'=(2.0/3.0);'native'=1.0;'balanced'=0.58;'ultra quality'=0.77;'ultra performance'=(1.0/3.0)}[$Choices['upscaler_mode']]
    $oh=[int]$Choices.output_mode.TrimEnd('p')
    $ow=[int]($oh*16/9)
    $width=16*[Math]::Round($ow*$ratio/16,[MidpointRounding]::AwayFromZero)
    $height=16*[Math]::Min([Math]::Floor($oh/16),[Math]::Round($oh*$ratio/16,[MidpointRounding]::AwayFromZero))
    [pscustomobject]@{Menu=($menu -join "`n")+"`n";Picture=$picture;Settings=$Choices;Ratio=$ratio;Output=("$ow"+"x$oh");Render=("$width"+"x$height")}
}
function Install-ViviPlan([string]$Folder,$Plan,[string]$Hash){
    $picture=Join-Path $Folder 'settings.ini'
    $menu=Join-Path $Folder 'menu_style.ini'
    if((Get-FileHash -LiteralPath $picture).Hash -cne $Hash -or (Test-Path -LiteralPath $menu)){throw 'Staged profile changed before launch.'}
    Confirm-ViviPreferences $Plan.Settings
    $utf8=[Text.UTF8Encoding]::new($false)
    $handle=[IO.File]::Open($menu,'CreateNew','Write','None')
    try {$handle.Write($utf8.GetBytes($Plan.Menu))}finally{$handle.Dispose()}
    if($Plan.Picture -cne [IO.File]::ReadAllText($picture)){
        $tmp=$picture+'.vivi-'+[Guid]::NewGuid().ToString('N')
        [IO.File]::WriteAllText($tmp,$Plan.Picture,$utf8)
        [IO.File]::Move($tmp,$picture,$true)
    }
    if([IO.File]::ReadAllText($picture) -cne $Plan.Picture -or [IO.File]::ReadAllText($menu) -cne $Plan.Menu){throw 'Profile did not verify.'}
}

# Capture only settings the launcher owns. Missing menu keys can mean a
# deliberate reset to engine defaults. Keep all unknown keys in the save.
function Get-ViviEndSettings([string]$Folder,[Collections.IDictionary]$Started){
    Confirm-ViviPreferences $Started
    $schema=Get-ViviOptions
    $copy=[ordered]@{}
    foreach($key in $schema.Keys){$copy[$key]=$Started[$key]}
    $engineDefaults=@{style='classic';dry_gain='0';dry_peaks='off';dry_mute='off';display_mode='windowed';perf_overlay='0';panel_corner='top-left';panel_scale='100';panel_small_detail='1';panel_opacity='50';ds_trigger_strength='strong';ds_lightbar='dynamic';haptics_gain='8'}
    foreach($file in 'menu_style.ini','settings.ini'){
        $f=Join-Path $Folder $file
        if(!(Test-Path -LiteralPath $f -PathType Leaf) -or (Get-Item -LiteralPath $f).Length -gt 512KB){throw 'Check saved settings.'}
        if($file -eq 'menu_style.ini'){
            foreach($k in $engineDefaults.Keys){$copy[$k]=$engineDefaults[$k]}
        }
        foreach($l in [IO.File]::ReadLines($f)){
            if($l -notmatch '^\s*([a-z_]+)\s*=\s*"?([^";#]+)"?\s*(?:[#;].*)?$'){continue}
            $k=$Matches[1].ToLowerInvariant()
            $v=$Matches[2].Trim().ToLowerInvariant()
            if($k -eq 'frame_generation' -and $v -eq 'default'){$v='off'}
            if($k -in 'console_mode','output_mode','external_mods','mod_order' -or !$schema.Contains($k) -or ($file -eq 'menu_style.ini') -ne $engineDefaults.Contains($k)){continue}
            if($schema[$k] -ccontains $v){$copy[$k]=$v}
        }
    }
    Confirm-ViviPreferences $copy
    return $copy
}

function Get-ViviEnvironment([Collections.IDictionary]$Choices,[switch]$LockGeneration){
    Confirm-ViviPreferences $Choices
    $envs=@{LARP_PANEL_X=$Choices.panel_x; LARP_PANEL_Y=$Choices.panel_y; LARP_UPSCALER=$Choices.upscaler}
    if($LockGeneration){
        $envs.LARP_FRAME_GENERATION=$Choices.frame_generation
        $envs.LARP_FRAME_GENERATOR=$Choices.frame_generator
    }
    if($Choices.upscaler -eq 'dlss'){$envs.LARP_DLSS_PRESET='K'}
    if($Choices.external_mods -eq 'off'){$envs.LARP_NO_MODS='1'}
    elseif($Choices.mod_order){$envs.LARP_MOD_ORDER=$Choices.mod_order}
    return $envs
}

function Get-ViviDevices {
    # Win32_VideoController.AdapterRAM is a 32-bit field. Match the full
    # driver value instead and leave memory unknown when it cannot be read.
    $video=@(Get-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Video\*\0000' -ErrorAction SilentlyContinue)
    $all=try{@(Get-CimInstance Win32_VideoController -OperationTimeoutSec 3 -ErrorAction Stop)}catch{@()}
    foreach($d in $all){
        if(!$d.Name -or $d.ConfigManagerErrorCode -ne 0){continue}
        $r=@($video|Where-Object {$_.MatchingDeviceId -and $d.PNPDeviceID.StartsWith($_.MatchingDeviceId,[StringComparison]::OrdinalIgnoreCase) -and $_.DriverVersion -eq $d.DriverVersion})
        $mem=@($r |ForEach-Object {$_.'HardwareInformation.qwMemorySize'} |Where-Object {$_ -gt 0 -and $_ -lt 2TB}|Sort-Object -Unique)
        $m=if($mem.Count -eq 1){[long]$mem[0]}else{0L}
        [pscustomobject]@{Name=$d.Name;Driver=$d.DriverVersion;Bytes=$m;Vendor=([string]$d.PNPDeviceID -split 'VEN_|&')[1]}
    }
}
function Get-ViviOffers($Devices,[string]$History){
    $devicesFound=@($Devices|Where-Object {$_})
    $offers=[ordered]@{fsr=$null;mvfg=$null;dlss=$null;ditto=$null}
    $selected=$devicesFound |Sort-Object Bytes -Descending|Select-Object -First 1
    $prior=$false
    if($History -and [IO.File]::Exists($History)){
        # Colour is optional. Match the same adapter and generator fields for
        # console-formatted logs and plain redirected output.
        $lines=@((Get-Content -LiteralPath $History -TotalCount 120) -replace '(?:\x1B\[|\x9B)[0-?]*[ -/]*[@-~]','')
        foreach($d in $devicesFound){
            $id='^\s*gpu\s+'+[regex]::Escape($d.Name)+' \(vendor [^)]*\), driver '+[regex]::Escape($d.Driver)+'(?:\s|,|$)'
            if(!($lines -match $id)){continue}
            $selected=$d
            $prior=$true
            foreach($line in $lines){
                if($line -match '^\s*dlss\s+frame generation by (FSR|MVFG|DLSS|DittoSR) (available: at most ([1-5]) generated|not there:)'){
                    $key=$Matches[1].ToLowerInvariant().Replace('dittosr','ditto')
                    $offers[$key]=if($Matches[3]){1+[int]$Matches[3]}else{0}
                }
            }
            break
        }
    }
    if($devicesFound.Count -and !($devicesFound|Where-Object {$_.Vendor -eq '10DE' -or $_.Name -match 'NVIDIA'})){$offers.dlss=0}
    [pscustomobject]@{Card=$selected;Verified=$prior;Max=$offers;All=$devicesFound}
}
function Confirm-ViviHardware($Profile,$Hardware){
    Confirm-ViviPreferences $Profile
    $key=$Profile.frame_generator
    if($Profile.frame_generation -ne 'off'){
        $n=[int]$Profile.frame_generation.Substring(0,1)
        $cap=$Hardware.Max[$key]
        if(($null -ne $cap -and $n -gt $cap) -or ($key -in 'fsr','ditto' -and $n -ne 2)){
            throw 'The selected frame generator or multiplier is unavailable. Choose a supported option or Off.'
        }
    }
    if($Profile.upscaler -eq 'dlss' -and $Hardware.All.Count -and !($Hardware.All|Where-Object {$_.Vendor -eq '10DE' -or $_.Name -match 'NVIDIA'})){
        throw 'DLSS needs a compatible NVIDIA GPU. Choose FSR under Graphics.'
    }
}

# The .bin inventories contain input descriptions. Ignore them, .tmp files,
# empty entries and manifests. Stop at the first actual cache object.
function Find-ViviEntry([string]$Root,[int]$Digits) {
    if(![IO.Directory]::Exists($Root)){return $false}
    foreach($sub in [IO.Directory]::EnumerateDirectories($Root,'??')){
        if([IO.Path]::GetFileName($sub) -notmatch '^[0-9a-f]{2}$' -or ([IO.File]::GetAttributes($sub) -band [IO.FileAttributes]::ReparsePoint)){continue}
        foreach($path in [IO.Directory]::EnumerateFiles($sub)){
            if([IO.Path]::GetFileName($path) -notmatch "^[0-9a-f]{$Digits}$"){continue}
            $info=[IO.FileInfo]::new($path)
            if(!$info.LinkTarget -and $info.Length -gt 0){return $true}
        }
    }
    return $false
}
function Get-ViviCacheState([string]$Root,[string]$Driver) {
    if(!$Root){return 'Unknown'}
    try{
        if(Find-ViviEntry (Join-Path $Root 'shaders') 62){return 'Found'}
        $pipe=Join-Path $Root 'pipelines'
        if([IO.Directory]::Exists($pipe)){
            $v=[version]::new()
            $mask='*'
            if([version]::TryParse($Driver,[ref]$v) -and $v.Revision -ge 0){
                $mask=('{0:x4}{1:x4}{2:x4}{3:x4}' -f $v.Major,$v.Minor,$v.Build,$v.Revision)
            }
            foreach($d in [IO.Directory]::EnumerateDirectories($pipe,"blobs-windows-v1-*-$mask-plain")){
                if([IO.Path]::GetFileName($d) -notmatch '^blobs-windows-v1-[0-9a-f]{64}-[0-9a-f]{16}-plain$' -or ([IO.File]::GetAttributes($d) -band [IO.FileAttributes]::ReparsePoint)){continue}
                if(Find-ViviEntry $d 30){return 'Found'}
            }
        }
        return 'Empty'
    }catch{return 'Unknown'}
}

# The caller holds the same exclusive lock used for Play and confirms the
# preview before import. Discovery and validation never create directories.
function Assert-ViviSavePath([string]$Path){
    if($Path -notmatch '\A[A-Za-z]:\\[^:*?"<>|/\x00-\x1f]+\z' -or
       $Path -match '[ .](?:\\|$)|~[0-9]+(?:\.[^\\]*)?(?:\\|$)' -or
       [IO.Path]::GetFullPath($Path) -ine $Path -or
       [IO.DriveInfo]::new($Path.Substring(0,3)).DriveType -notin 'Fixed','Removable'){
        throw 'Choose a full local folder path without relative names.'
    }
    for($p=$Path;$p.Length -gt 3;$p=[IO.Path]::GetDirectoryName($p)){
        try{$attrs=[IO.File]::GetAttributes($p)}
        catch [IO.FileNotFoundException],[IO.DirectoryNotFoundException]{continue}
        if($attrs -band [IO.FileAttributes]::ReparsePoint){throw 'Linked save folders are unsupported.'}
    }
}
function Test-ViviSaveManifest([string]$Folder,$Files){
    if(!$Files.ContainsKey('manifest')){throw 'Missing save manifest.'}
    $bytes=[IO.File]::ReadAllBytes("$Folder\manifest")
    $utf=[Text.UTF8Encoding]::new($false,$true)
    $i=0
    $fields=0
    while($i -lt $bytes.Length){
        if($i+4 -gt $bytes.Length -or $fields -gt 4097){throw 'Invalid save manifest.'}
        $size=[BitConverter]::ToUInt32($bytes,$i)
        $i+=4
        if($size -gt ($bytes.Length-$i) -or (!$size -and $fields -ne 1)){throw 'Incomplete save manifest.'}
        $value=$utf.GetString($bytes,$i,$size)
        if($value.Contains([char]0)){throw 'Invalid save name.'}
        $i+=$size
        $fields++
    }
    $blobs=$fields-2
    if($blobs -lt 0 -or $Files.Count -ne (1+$blobs+[int]$Files.ContainsKey('blobs'))){throw 'Incomplete save version.'}
    if($Files.ContainsKey('blobs')){
        $count=[IO.File]::ReadAllBytes("$Folder\blobs")
        if($count.Length -ne 4 -or [BitConverter]::ToUInt32($count,0) -ne $blobs){throw 'Save blob count mismatch.'}
    }
    for($j=0;$j -lt $blobs;$j++){if(!$Files.ContainsKey([string]$j)){throw 'Missing save payload.'}}
}
function Get-ViviSaveInventory([string]$Path,[string]$Profile,[switch]$AllowEmpty){
    Assert-ViviSavePath $Path
    if($Profile -cnotmatch '\A[A-Fa-f0-9]{8}\z'){throw 'Choose a valid player profile.'}
    $Profile=$Profile.ToUpperInvariant()
    $queue=[Collections.Generic.Queue[string]]::new()
    $queue.Enqueue($Path)
    $map=[Collections.Generic.SortedDictionary[string,string]]::new([StringComparer]::Ordinal)
    $items=0
    $bytes=0L
    $versions=0
    while($queue.Count){
        $folder=$queue.Dequeue()
        $relative=[IO.Path]::GetRelativePath($Path,$folder)
        $depth=if($relative -eq '.'){0}else{$relative.Split('\').Length}
        $files=@{}
        foreach($entry in [IO.DirectoryInfo]::new($folder).EnumerateFileSystemInfos()){
            $items++
            if($items -gt 8192 -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Too many entries or a linked entry in saves.'}
            $name=$entry.Name
            if($entry -is [IO.DirectoryInfo]){
                $ok=switch($depth){
                    0 {$name -ceq '0009000000000001'}
                    1 {$name -ieq "00000000-0000-0000-0000-0000$Profile"}
                    2 {$name -cmatch '\A[A-Za-z0-9_%\-]{1,128}~[0-9a-f]{16}\z'}
                    3 {$name -cmatch '\Av[1-9][0-9]{0,19}\z' -and [uint64]::TryParse($name.Substring(1),[ref]$null)}
                    default {$false}
                }
                if(!$ok){throw 'Unsupported save structure, wrong profile, or unfinished save. Choose a complete local saves folder.'}
                $queue.Enqueue($entry.FullName)
                continue
            }
            if($depth -ne 4 -or $name -cnotmatch '\A(?:manifest|blobs|0|[1-9][0-9]{0,3})\z' -or $files.ContainsKey($name)){throw 'Unexpected file in saves.'}
            if($entry.Length -gt 128MB -or ($name -eq 'manifest' -and $entry.Length -gt 256KB) -or ($name -eq 'blobs' -and $entry.Length -ne 4)){throw 'Unexpected save file size.'}
            $bytes+=$entry.Length
            if($bytes -gt 512MB -or $map.Count -ge 4096){throw 'Save inventory exceeds 512 MiB or 4096 files.'}
            $files[$name]=$true
            $map.Add("$relative\$name",(Get-FileHash -LiteralPath $entry.FullName -ErrorAction Stop).Hash)
        }
        if($depth -eq 4){
            Test-ViviSaveManifest $folder $files
            $versions++
        }
    }
    if(!$versions -and !$AllowEmpty){throw 'No complete local save was found.'}
    $lines=[Text.StringBuilder]::new()
    foreach($key in $map.Keys){$null=$lines.Append($key).Append(':').AppendLine($map[$key])}
    $hash=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($lines.ToString())))
    return @{Profile=$Profile;Path=$Path;Bytes=$bytes;Count=$map.Count;Digest=$hash;Files=$map}
}
function Get-ViviSavePreview([string]$Folder,[string]$Profile){
    $folder=$Folder.TrimEnd('\')
    Assert-ViviSavePath $folder
    if($Profile -cnotmatch '\A[0-9A-Fa-f]{8}\z'){throw 'Choose a valid player profile.'}
    $paths=if([IO.Path]::GetFileName($folder) -ieq 'saves'){$folder}else{@("$folder\saves","$folder\$Profile\saves","$folder\data\$Profile\saves")}
    foreach($path in $paths){
        Assert-ViviSavePath $path
        if([IO.Directory]::Exists($path)){
            $preview=Get-ViviSaveInventory $path $Profile
            $preview.Remove('Files')
            return $preview
        }
    }
    throw 'Choose a saves folder, its profile folder or the parent containing data for this profile.'
}
function Import-ViviSave($Preview,[string]$ProfileRoot,[string]$Profile){
    $root=$ProfileRoot.TrimEnd('\')
    Assert-ViviSavePath $root
    $source=Get-ViviSaveInventory $Preview.Path $Profile
    if($Preview.Profile -cne $source.Profile -or $source.Digest -cne $Preview.Digest -or $source.Bytes -ne $Preview.Bytes -or $source.Count -ne $Preview.Count){
        throw 'Save selection changed. Review it again before importing.'
    }
    $dest="$root\saves"
    $parent=[IO.Path]::GetDirectoryName($root)
    $backupBase=[IO.Path]::Combine($parent,'Save backups')
    Assert-ViviSavePath $backupBase
    Assert-ViviSavePath $dest
    $src=$source.Path+'\'
    $comparison=[StringComparison]::OrdinalIgnoreCase
    if($src.StartsWith($root+'\',$comparison) -or ($root+'\').StartsWith($src,$comparison) -or ($backupBase+'\').StartsWith($src,$comparison)){
        throw 'Select a save from a separate folder.'
    }
    if([IO.File]::Exists($dest) -or [IO.File]::Exists($root)){throw 'Destination must be a profile folder.'}
    $existing=[IO.Directory]::Exists($dest)
    if($existing){$prior=Get-ViviSaveInventory $dest $Profile -AllowEmpty}
    $id=[guid]::NewGuid().ToString('N')
    $stage=[IO.Path]::Combine($parent,".vivi-save-$id")
    $backup=$null
    $moved=$false
    $placed=$false
    $null=[IO.Directory]::CreateDirectory($stage)
    Assert-ViviSavePath $stage
    try{
        foreach($key in $source.Files.Keys){
            $from=[IO.Path]::Combine($source.Path,$key)
            $to=[IO.Path]::Combine($stage,$key)
            Assert-ViviSavePath $from
            $null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
            # Copy the unnamed data stream only, with no permissions or alternate streams.
            $inputFile=[IO.File]::Open($from,'Open','Read','Read')
            try{
                $outputFile=[IO.File]::Open($to,'CreateNew','Write','None')
                try{$inputFile.CopyTo($outputFile);$outputFile.Flush($true)}finally{$outputFile.Dispose()}
            }finally{$inputFile.Dispose()}
        }
        if((Get-ViviSaveInventory $stage $Profile).Digest -cne $source.Digest -or
           (Get-ViviSaveInventory $source.Path $Profile).Digest -cne $source.Digest){throw 'Save contents changed during transfer.'}
        $null=[IO.Directory]::CreateDirectory($root)
        Assert-ViviSavePath $dest
        if($existing){
            if((Get-ViviSaveInventory $dest $Profile -AllowEmpty).Digest -cne $prior.Digest){throw 'The current save changed. Close the game first.'}
            $backupFolder=[IO.Path]::Combine($backupBase,($source.Profile+'-'+[DateTime]::Now.ToString('yyyyMMdd-HHmmss')+'-'+$id))
            $null=[IO.Directory]::CreateDirectory($backupFolder)
            Assert-ViviSavePath $backupFolder
            $backup="$backupFolder\saves"
            [IO.Directory]::Move($dest,$backup)
            $moved=$true
            if((Get-ViviSaveInventory $backup $Profile -AllowEmpty).Digest -cne $prior.Digest){throw 'The save backup could not be verified.'}
        }
        [IO.Directory]::Move($stage,$dest)
        $placed=$true
        $result=Get-ViviSavePreview $dest $Profile
        if($result.Digest -cne $source.Digest){throw 'The installed save could not be verified.'}
        $result.Backup=$backup
        return $result
    }catch{
        $failure=$_.Exception.Message
        try{
            if($placed){[IO.Directory]::Move($dest,$stage)}
            if($moved){[IO.Directory]::Move($backup,$dest)}
        }catch{throw "Restore requires review. Original save backup: $backup. Import copy: $stage. $failure"}
        # Do not recursively delete an untrusted tree on failure. Remove only
        # the known files and now-empty folders under this private staging ID.
        try{
            foreach($key in $source.Files.Keys){
                $part=[IO.Path]::Combine($stage,$key)
                Assert-ViviSavePath $part
                if([IO.File]::Exists($part)){[IO.File]::Delete($part)}
                for($d=[IO.Path]::GetDirectoryName($part);$d.Length -gt $stage.Length;$d=[IO.Path]::GetDirectoryName($d)){
                    if([IO.Directory]::Exists($d) -and ![IO.Directory]::EnumerateFileSystemEntries($d).GetEnumerator().MoveNext()){[IO.Directory]::Delete($d,$false)}
                }
            }
            [IO.Directory]::Delete($stage,$false)
        }catch{throw "$failure Review the incomplete staging folder at $stage."}
        throw $failure
    }
}
