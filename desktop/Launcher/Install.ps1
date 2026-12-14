#requires -Version 7.2
# A signed package is staged outside the current installation. Only a
# complete, verified version can become current, at the next launcher start.
function Confirm-ViviBundle([string]$Folder,[string]$Number,[string]$PublicKey,[switch]$Extract){
    $ErrorActionPreference='Stop'
    $null=Get-ViviVersionValue $Number
    $allow='VIVI o7.exe','Launcher/VIVI.ps1','Launcher/Profile.ps1','Launcher/Portable.ps1','Launcher/Window.xaml','Launcher/VIVI.ico','Launcher/Install.ps1','Launcher/Updates.ps1','Launcher/RuntimeFiles.txt','Launcher/Becca.png','Runtime/Shaders.zip','Getting started.md','LICENSE.txt','Runtime/larp.exe'
    $app=Join-Path $Folder 'Application'
    $archive=Join-Path $Folder 'VIVI-o7-win-x64.zip'
    $json=Join-Path $Folder 'VIVI-o7-update.json'
    $sig=Join-Path $Folder 'VIVI-o7-update.sig'
    foreach($file in $json,$sig,$archive){Confirm-ViviLocalPath $file}
    if([IO.FileInfo]::new($json).Length -gt 16KB -or [IO.FileInfo]::new($sig).Length -ne 384){throw 'Invalid signature or manifest size.'}
    $bytes=[IO.File]::ReadAllBytes($json)
    Confirm-ViviManifestSignature $PublicKey $bytes ([IO.File]::ReadAllBytes($sig))
    $doc=Read-ViviReleaseJson $bytes
    $size=$doc['size'].GetInt64()
    if($doc.Count -ne 4 -or $size -le 0 -or $size -gt 512MB -or $doc['version'].GetString() -cne $Number -or
        $doc['asset'].GetString() -cne 'VIVI-o7-win-x64.zip'){throw 'Wrong VIVI package.'}
    $stream=[IO.File]::Open($archive,'Open','Read','Read')
    try{
        if($stream.Length -ne $size -or [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) -ine $doc['sha256'].GetString()){
            throw 'The signed archive is missing or damaged.'
        }
        $stream.Position=0
        $zip=[IO.Compression.ZipArchive]::new($stream,'Read',$true)
        try{
            if($zip.Entries.Count -ne $allow.Count){throw 'Unexpected file count.'}
            $remaining=512MB
            foreach($name in $allow){
                $item=$zip.GetEntry($name)
                if(!$item -or $item.FullName -cne $name -or $item.Length -le 0 -or $item.Length -gt $remaining){throw "Check release file $name"}
                $remaining-=$item.Length
                $target=Join-Path $app $name
                Confirm-ViviLocalPath $target
                if($Extract){
                    $null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
                    [IO.Compression.ZipFileExtensions]::ExtractToFile($item,$target,$false)
                }
                $entryStream=$item.Open()
                try{$hash=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($entryStream))}
                finally{$entryStream.Dispose()}
                if($hash -cne (Get-FileHash -LiteralPath $target).Hash){throw "Verification failed for $name"}
            }
        }finally{$zip.Dispose()}
    }finally{$stream.Dispose()}
    # A player update may not introduce a session file or an extra DLL
    # next to the desktop entry. Local runtime providers stay in Runtime.
    foreach($dir in $app,"$app\Launcher"){
        foreach($fi in Get-ChildItem -LiteralPath $dir -Force){
            $rel=[IO.Path]::GetRelativePath($app,$fi.FullName).Replace('\','/')
            if($fi.LinkType -or ($fi.PSIsContainer -and $rel -cnotin 'Launcher','Runtime') -or
                (!$fi.PSIsContainer -and $rel -cnotin $allow)){throw "Unexpected item in installed application."}
        }
    }
    $exe=Join-Path $app 'VIVI o7.exe'
    if([Diagnostics.FileVersionInfo]::GetVersionInfo($exe).FileVersion -cne "$Number.0"){throw 'Unexpected application version.'}
    if($Extract){Expand-ViviShaders $app}
    else{
        foreach($row in Get-ViviInventory "$app\Launcher\RuntimeFiles.txt"){
            $p=Join-Path "$app\Runtime" $row.Name
            Confirm-ViviLocalPath $p
            if(![IO.File]::Exists($p) -or [IO.FileInfo]::new($p).Length -ne $row.Size -or (Get-FileHash -LiteralPath $p).Hash -cne $row.Hash){throw 'VIVI support files changed.'}
        }
    }
    return $exe
}
function Get-ViviNextEntry([string]$Player,[string]$Installed,[string]$PublicKey){
    $root=Join-Path $Player 'Updates'
    $marker=Join-Path $root 'current.txt'
    Confirm-ViviLocalPath $marker
    if(![IO.File]::Exists($marker)){return}
    if([IO.FileInfo]::new($marker).Length -gt 42){throw 'Invalid current version.'}
    $v=[IO.File]::ReadAllText($marker)
    if((Get-ViviVersionValue $v) -le (Get-ViviVersionValue $Installed)){return}
    return Confirm-ViviBundle "$root\$v" $v $PublicKey
}
function Get-ViviInventory([string]$File) {
    Confirm-ViviLocalPath $File
    if([IO.FileInfo]::new($File).Length -gt 128KB){throw 'Unexpected provider list size.'}
    $seen=@{}
    foreach($line in [IO.File]::ReadAllLines($File)){
        if($line -cnotmatch '\A([0-9A-F]{64}) ([0-9]{1,9}) (shader-replace/(?:nvidia-od/)?(?:heap-2097152/)?[a-f0-9]{16}\.(?:compute|pixel|mesh|vertex)\.(?:dxil|views|interface)|(?:D3D12/|dlss/|fsr/)?[a-zA-Z0-9_]+\.dll)\z'){throw 'Unexpected provider path.'}
        $n=$Matches[3]
        if($seen.ContainsKey($n)){throw 'Duplicate provider.'}
        $seen[$n]=$true
        [pscustomobject]@{Hash=$Matches[1];Size=[long]$Matches[2];Name=$n;Shader=$n.StartsWith('shader-replace/')}
    }
    if($seen.Count -ne 254){throw 'Incomplete runtime dependency list.'}
}
function Expand-ViviShaders([string]$App) {
    $list=@(Get-ViviInventory "$App\Launcher\RuntimeFiles.txt"|Where-Object Shader)
    $source="$App\Runtime\Shaders.zip"
    Confirm-ViviLocalPath $source
    $archive=[IO.Compression.ZipFile]::OpenRead($source)
    try {
        if($list.Count -ne 243 -or $archive.Entries.Count -ne $list.Count){throw 'Incomplete shader package.'}
        $left=128MB
        foreach($row in $list){
            $item=$archive.GetEntry($row.Name)
            $left-=$row.Size
            if(!$item -or $item.Length -ne $row.Size -or $row.Size -le 0 -or $left -lt 0){throw 'Incomplete replacement shader.'}
            $target=Join-Path "$App\Runtime" $row.Name
            Confirm-ViviLocalPath $target
            $null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
            [IO.Compression.ZipFileExtensions]::ExtractToFile($item,$target,$false)
            if((Get-FileHash -LiteralPath $target).Hash -cne $row.Hash){throw 'Shader copy failed.'}
        }
    }finally{$archive.Dispose()}
}
function Copy-ViviLocalProviders([string]$Previous,[string]$OldHash,[string]$New){
    # Only the 11 verified support libraries travel from one version to the next.
    # Each release carries its own compiled replacements in the signed archive.
    if(!$Previous -or ![IO.File]::Exists($Previous)){throw 'Complete setup before updating.'}
    Confirm-ViviLocalPath $Previous
    if([IO.Path]::GetFileName($Previous) -ine 'larp.exe' -or (Get-FileHash -LiteralPath $Previous).Hash -cne $OldHash){throw 'Check the current VIVI runtime.'}
    $dir=[IO.Path]::GetDirectoryName($Previous)
    $app=[IO.Path]::GetDirectoryName($New)
    $files=@(Get-ViviInventory "$app\Launcher\RuntimeFiles.txt"|Where-Object {!$_.Shader})
    if($files.Count -ne 11){throw 'Incomplete provider list.'}
    foreach($row in $files){
        $p=Join-Path $dir $row.Name
        Confirm-ViviLocalPath $p
        if(![IO.File]::Exists($p) -or [IO.FileInfo]::new($p).Length -ne $row.Size -or (Get-FileHash -LiteralPath $p).Hash -cne $row.Hash){throw "Run setup to verify $($row.Name)."}
        $dest=Join-Path $New $row.Name
        Confirm-ViviLocalPath $dest
        $null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
        [IO.File]::Copy($p,$dest,$false)
        if((Get-FileHash -LiteralPath $dest).Hash -cne $row.Hash){throw 'Provider copy changed.'}
    }
}
function Install-ViviStable($Update,[string]$Player,[string]$Installed,[string]$PublicKey,[string]$Previous,[string]$OldHash){
    $ErrorActionPreference='Stop'
    $v=$Update.Version
    if($Update.State -cne 'available' -or (Get-ViviVersionValue $v) -le (Get-ViviVersionValue $Installed)){throw 'No newer stable package.'}
    $root=Join-Path $Player 'Updates'
    $marker=Join-Path $root 'current.txt'
    foreach($p in $root,$marker,"$Player\play.lock","$Player\active.json","$root\$v"){Confirm-ViviLocalPath $p}
    $null=[IO.Directory]::CreateDirectory($root)
    if([IO.File]::Exists("$Player\active.json")){throw 'Finish the current session before installing an update.'}
    $lock=[IO.File]::Open("$Player\play.lock",'OpenOrCreate','ReadWrite','None')
    try{
        if([IO.File]::Exists("$Player\active.json")){throw 'Finish the current session first.'}
        if([IO.File]::Exists($marker)){
            if([IO.FileInfo]::new($marker).Length -gt 42){throw 'Invalid version pointer.'}
            if((Get-ViviVersionValue ([IO.File]::ReadAllText($marker))) -ge (Get-ViviVersionValue $v)){throw 'An equal or newer version is installed.'}
        }
        if(![IO.Directory]::Exists("$root\$v")){
            $staging=Join-Path $root ('.pending-'+[guid]::NewGuid().ToString('N'))
            $null=[IO.Directory]::CreateDirectory($staging)
            $null=Invoke-ViviFetch -Update $Update -Destination "$staging\VIVI-o7-win-x64.zip"
            [IO.File]::WriteAllBytes("$staging\VIVI-o7-update.json",$Update.ManifestBytes)
            [IO.File]::WriteAllBytes("$staging\VIVI-o7-update.sig",$Update.SignatureBytes)
            $null=Confirm-ViviBundle $staging $v $PublicKey -Extract
            Copy-ViviLocalProviders $Previous $OldHash "$staging\Application\Runtime"
            [IO.Directory]::Move($staging,"$root\$v")
        }
        $null=Confirm-ViviBundle "$root\$v" $v $PublicKey
        $new=Join-Path $root ([guid]::NewGuid().ToString('N')+'.tmp')
        [IO.File]::WriteAllText($new,$v)
        [IO.File]::Move($new,$marker,$true)
        return $v
    }finally{$lock.Dispose()}
}
