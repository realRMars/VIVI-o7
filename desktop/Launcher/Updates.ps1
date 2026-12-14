#requires -Version 7.2
# Dot-source this file once in the worker runspace. The trusted key comes from
# the installed application. No executable, script or update is run here.

function Test-ViviReleaseUri([Uri]$Uri,[switch]$Redirect){
    if(!$Uri -or !$Uri.IsAbsoluteUri -or $Uri.Scheme -cne 'https' -or $Uri.Port -ne 443 -or
       $Uri.UserInfo -or $Uri.Fragment -or !$Uri.IsWellFormedOriginalString()){return $false}
    if($Redirect){
        return $Uri.IdnHost -cin 'release-assets.githubusercontent.com','objects.githubusercontent.com','github-releases.githubusercontent.com'
    }
    return ($Uri.OriginalString -ceq 'https://api.github.com/repos/realRMars/VIVI-o7/releases/latest' -or
        $Uri.OriginalString -cmatch '\Ahttps://github\.com/realRMars/VIVI-o7/releases/download/(?:vivi-)?v(?:0|[1-9][0-9]{0,9})(?:\.(?:0|[1-9][0-9]{0,9})){2}/VIVI-o7-(?:win-x64\.zip|update\.json|update\.sig)\z')
}

# Always GET. An asset may redirect to GitHub's storage hosts. The API cannot
# redirect. Read bounded chunks under one deadline, including all redirects.
function Invoke-ViviTransfer([string]$Url,[long]$Limit,[IO.Stream]$Output){
    $uri=[Uri]::new($Url,[UriKind]::Absolute)
    if(!(Test-ViviReleaseUri $uri)){throw 'Untrusted VIVI update address.'}
    $isApi=$uri.IdnHost -ceq 'api.github.com'
    $seconds=if($Url.EndsWith('.zip')){180}else{12}
    $deadline=[Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds($seconds))
    $handler=[Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect=$false
    $handler.UseCookies=$false
    $handler.UseDefaultCredentials=$false
    $handler.MaxResponseHeadersLength=32
    $client=[Net.Http.HttpClient]::new($handler)
    try {
        $client.DefaultRequestHeaders.UserAgent.ParseAdd('VIVI-o7-Updater/1.0')
        if($isApi){$client.DefaultRequestHeaders.Accept.ParseAdd('application/vnd.github+json')}
        for($hop=0;$hop -le 3;$hop++){
            $request=[Net.Http.HttpRequestMessage]::new([Net.Http.HttpMethod]::Get,$uri)
            $reply=$null
            try {
                $reply=$client.SendAsync($request,[Net.Http.HttpCompletionOption]::ResponseHeadersRead,$deadline.Token).GetAwaiter().GetResult()
                $status=[int]$reply.StatusCode
                if($status -in 301,302,303,307,308){
                    if($isApi -or $hop -eq 3 -or !(Test-ViviReleaseUri $reply.Headers.Location -Redirect)){
                        throw 'The VIVI release service returned an unexpected redirect.'
                    }
                    $uri=$reply.Headers.Location
                    continue
                }
                if($isApi -and $status -eq 404){return 404}
                if($status -ne 200){throw "GitHub returned HTTP $status while checking this release."}
                $length=$reply.Content.Headers.ContentLength
                if($null -ne $length -and $length -gt $Limit){throw 'The release response is too large.'}
                if($reply.Content.Headers.ContentEncoding.Count -ne 0){throw 'Unexpected content encoding in the release response.'}
                $source=$reply.Content.ReadAsStreamAsync($deadline.Token).GetAwaiter().GetResult()
                $buffer=[byte[]]::new(65536)
                $total=0L
                while(($count=$source.ReadAsync($buffer,0,$buffer.Length,$deadline.Token).GetAwaiter().GetResult()) -gt 0){
                    $total+=$count
                    if($total -gt $Limit){throw 'The release response exceeded its size limit.'}
                    $Output.Write($buffer,0,$count)
                }
                if($null -ne $length -and $total -ne $length){throw 'The release response was incomplete.'}
                return 200
            } finally {
                if($reply){$reply.Dispose()}
                $request.Dispose()
            }
        }
    } catch [OperationCanceledException] {
        throw 'The VIVI update request timed out. Try again on a reliable connection.'
    } catch [Net.Http.HttpRequestException] {
        throw 'Could not reach GitHub securely. Check your connection and try again.'
    } finally {
        $client.Dispose()
        $deadline.Dispose()
    }
}
function Read-ViviReleaseBytes([string]$Url,[long]$Limit){
    $sink=[IO.MemoryStream]::new()
    try {
        $status=Invoke-ViviTransfer $Url $Limit $sink
        if($status -eq 404 -and $Url -ceq 'https://api.github.com/repos/realRMars/VIVI-o7/releases/latest'){return $null}
        if($status -ne 200 -or !$sink.Length -or $sink.Length -gt $Limit){throw 'Incomplete VIVI release metadata.'}
        return ,$sink.ToArray()
    } finally {$sink.Dispose()}
}

function Confirm-ViviManifestSignature([string]$PublicKey,[byte[]]$Manifest,[byte[]]$Signature){
    if($Signature.Length -ne 384){throw 'Expected a 384-byte RSA-3072 signature.'}
    if(!$PublicKey -or $PublicKey.Length -gt 1024){throw 'A trusted VIVI update public key is required.'}
    # Windows PowerShell hosts using .NET 6 cannot invoke ReadOnlySpan overloads directly.
    if(!('ViviUpdate.Signature3072' -as [type])){
        Add-Type -TypeDefinition @'
using System;
using System.Security.Cryptography;
namespace ViviUpdate {
    public static class Signature3072 {
        public static bool Verify(string spki, byte[] bytes, byte[] sig) {
            try {
                byte[] key = Convert.FromBase64String(spki);
                using var rsa = RSA.Create();
                rsa.ImportSubjectPublicKeyInfo(key, out int used);
                if (used != key.Length || rsa.KeySize != 3072 || sig.Length != 384) return false;
                return rsa.VerifyData(bytes, sig, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
            } catch (FormatException) { return false; }
              catch (CryptographicException) { return false; }
        }
    }
}
'@
    }
    if(![ViviUpdate.Signature3072]::Verify($PublicKey,$Manifest,$Signature)){
        throw 'The VIVI release signature does not match the trusted public key. No update was accepted.'
    }
}

function ConvertFrom-ViviReleaseObject([Text.Json.JsonElement]$Element){
    if($Element.ValueKind -ne 'Object'){throw 'A release object was expected.'}
    $map=[Collections.Generic.Dictionary[string,Text.Json.JsonElement]]::new([StringComparer]::Ordinal)
    $seen=[Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach($pair in $Element.EnumerateObject()){
        if(!$seen.Add($pair.Name)){throw 'Duplicate key in VIVI release metadata.'}
        $map.Add($pair.Name,$pair.Value)
    }
    return $map
}
function Read-ViviReleaseJson([byte[]]$Bytes){
    $text=[Text.UTF8Encoding]::new($false,$true).GetString($Bytes)
    $options=[Text.Json.JsonDocumentOptions]::new()
    $options.MaxDepth=24
    $doc=[Text.Json.JsonDocument]::Parse($text,$options)
    try {return ConvertFrom-ViviReleaseObject $doc.RootElement.Clone()}
    finally {$doc.Dispose()}
}
function Get-ViviVersionValue([string]$Number){
    if($Number -cnotmatch '\A(?:0|[1-9][0-9]{0,9})(?:\.(?:0|[1-9][0-9]{0,9})){2}\z'){
        throw 'Use a stable three-part version such as 1.2.3.'
    }
    $parsed=$null
    if(![version]::TryParse($Number,[ref]$parsed)){throw 'Version component out of range.'}
    return $parsed
}
function New-ViviReleaseResult([string]$State,[string]$Tag='',[string]$Version='',[string]$Hash='',[long]$Size=0,[string]$Url=''){
    $notes='https://github.com/realRMars/VIVI-o7/releases'
    if($Tag -cmatch '\A[A-Za-z0-9][A-Za-z0-9._-]{0,79}\z'){$notes+="/tag/$Tag"}
    return [pscustomobject]@{State=$State;Version=$Version;Hash=$Hash;Size=$Size;Url=$Url;Tag=$Tag;NotesUrl=$notes}
}

# Verify only the stable public release. The unsigned index locates the files,
# while the signed raw bytes bind the version, file name, digest and exact size.
function Get-ViviUpdate([string]$Installed,[string]$PublicKey){
    $ErrorActionPreference='Stop'
    $script:ViviVerifiedUpdate=$null
    $localVersion=Get-ViviVersionValue $Installed
    $bytes=Read-ViviReleaseBytes 'https://api.github.com/repos/realRMars/VIVI-o7/releases/latest' 1MB
    if($null -eq $bytes){return New-ViviReleaseResult 'no-release'}
    $release=Read-ViviReleaseJson $bytes
    foreach($key in 'prerelease','draft'){
        if(!$release.ContainsKey($key) -or $release[$key].ValueKind -notin 'False','True'){
            throw 'The GitHub release is missing its stable release status.'
        }
        if($release[$key].GetBoolean()){return New-ViviReleaseResult 'no-release'}
    }
    if(!$release.ContainsKey('tag_name') -or $release['tag_name'].ValueKind -ne 'String' -or
       !$release.ContainsKey('assets') -or $release['assets'].ValueKind -ne 'Array'){
        throw 'The GitHub release is missing its tag or assets.'
    }
    $tag=$release['tag_name'].GetString()
    $package='VIVI-o7-win-x64.zip'
    $manifest='VIVI-o7-update.json'
    $signature='VIVI-o7-update.sig'
    $names=@($package,$manifest,$signature)
    $files=@{}
    foreach($entry in $release['assets'].EnumerateArray()){
        $asset=ConvertFrom-ViviReleaseObject $entry
        if(!$asset.ContainsKey('name') -or $asset['name'].ValueKind -ne 'String'){throw 'Missing release asset name.'}
        $name=$asset['name'].GetString()
        if($names -notcontains $name){continue}
        if($names -cnotcontains $name -or $files.ContainsKey($name)){throw 'Ambiguous VIVI release assets.'}
        $files[$name]=$asset
    }
    $stable=($tag -cmatch '\A(?:vivi-)?v([0-9]{1,10}\.[0-9]{1,10}\.[0-9]{1,10})\z')
    $number=if($stable){$Matches[1]}else{''}
    if($files.Count -eq 0){
        if($tag -cnotmatch '\A[A-Za-z0-9][A-Za-z0-9._-]{0,79}\z'){$tag=''}
        return New-ViviReleaseResult 'source-only' $tag $number
    }
    if(!$stable){throw 'The latest release does not use a stable VIVI version tag.'}
    $remoteVersion=Get-ViviVersionValue $number
    if($remoteVersion -le $localVersion){return New-ViviReleaseResult 'current' $tag $number}
    if($files.Count -ne 3){throw 'The published Windows update is incomplete. Wait for the signed release.'}
    $base="https://github.com/realRMars/VIVI-o7/releases/download/$tag/"
    $limits=@{$manifest=16KB;$signature=384;$package=512MB}
    $sizes=@{}
    foreach($name in $names){
        $a=$files[$name]
        if(!$a.ContainsKey('browser_download_url') -or $a['browser_download_url'].ValueKind -ne 'String' -or
           ![string]::Equals($a['browser_download_url'].GetString(),($base+$name),[StringComparison]::Ordinal)){
            throw 'The update asset address does not match this GitHub release.'
        }
        if($a.ContainsKey('state') -and $a['state'].GetString() -cne 'uploaded'){throw 'The release is still uploading.'}
        if(!$a.ContainsKey('size') -or $a['size'].ValueKind -ne 'Number'){throw 'Missing release asset size.'}
        $sizes[$name]=$a['size'].GetInt64()
        if($sizes[$name] -lt 1 -or $sizes[$name] -gt $limits[$name]){throw 'Release asset size outside the allowed range.'}
    }
    if($sizes[$signature] -ne 384){throw 'Incorrect RSA-3072 signature size.'}
    $raw=Read-ViviReleaseBytes ($base+$manifest) $sizes[$manifest]
    $sig=Read-ViviReleaseBytes ($base+$signature) $sizes[$signature]
    if($raw.Length -ne $sizes[$manifest] -or $sig.Length -ne $sizes[$signature]){throw 'Incomplete release data.'}
    Confirm-ViviManifestSignature $PublicKey $raw $sig
    $body=Read-ViviReleaseJson $raw
    if($body.Count -ne 4){throw 'Unexpected update manifest fields.'}
    foreach($field in 'version','asset','sha256'){
        if(!$body.ContainsKey($field) -or $body[$field].ValueKind -ne 'String'){throw 'Invalid update manifest field.'}
    }
    if(!$body.ContainsKey('size') -or $body['size'].ValueKind -ne 'Number' -or $body['size'].GetInt64() -ne $sizes[$package]){
        throw 'Signed package size does not match GitHub.'
    }
    if(![string]::Equals($body['version'].GetString(),$number,[StringComparison]::Ordinal) -or
       ![string]::Equals($body['asset'].GetString(),$package,[StringComparison]::Ordinal)){
        throw 'Signed update version or file name does not match the release.'
    }
    $digest=$body['sha256'].GetString()
    if($digest -cnotmatch '\A[0-9A-Fa-f]{64}\z'){throw 'Invalid SHA-256 fingerprint in the update manifest.'}
    $hash=$digest.ToUpperInvariant()
    $size=$sizes[$package]
    $url=$base+$package
    $view=New-ViviReleaseResult 'available' $tag $number $hash $size $url
    $view|Add-Member -NotePropertyName ManifestBytes -NotePropertyValue $raw.Clone()
    $view|Add-Member -NotePropertyName SignatureBytes -NotePropertyValue $sig.Clone()
    # Keep a distinct, authenticated snapshot for this runspace. Never fetch a
    # string supplied by the UI or trust a reconstituted/modified result.
    $script:ViviVerifiedUpdate=@{View=$view;Version=$number;Tag=$tag;Hash=$hash;Size=$size;Url=$url;NotesUrl=$view.NotesUrl;ManifestBytes=$raw;SignatureBytes=$sig}
    return $view
}

function Invoke-ViviFetch($Update,[string]$Destination){
    $ErrorActionPreference='Stop'
    $verified=Get-Variable -Name ViviVerifiedUpdate -Scope Script -ValueOnly -ErrorAction SilentlyContinue
    if(!$verified -or ![object]::ReferenceEquals($verified.View,$Update) -or $Update.State -cne 'available'){
        throw 'Check for a signed VIVI update again before downloading.'
    }
    foreach($key in 'Version','Tag','Hash','Size','Url','NotesUrl'){
        if($verified[$key] -cne $Update.$key){throw 'Release details changed after verification. Check for updates again.'}
    }
    foreach($key in 'ManifestBytes','SignatureBytes'){
        if($Update.$key -isnot [byte[]] -or $verified[$key].Length -ne $Update.$key.Length -or
           [Convert]::ToBase64String($verified[$key]) -cne [Convert]::ToBase64String($Update.$key)){
            throw 'Signed release metadata changed. Check again before downloading.'
        }
    }
    if($Destination -cnotmatch '\A[A-Za-z]:\\[^:*?"<>|\x00-\x1f]+\z' -or
       [IO.Path]::GetFullPath($Destination) -ine $Destination -or
       [IO.DriveInfo]::new($Destination.Substring(0,3)).DriveType -notin 'Fixed','Removable' -or
       $Destination -match '(?:^|\\)(?:CON|NUL|AUX|PRN|COM[1-9]|LPT[1-9])(?:\.|\\|$)|[. ](?:\\|$)'){
        throw 'Choose a new absolute download path on a local drive.'
    }
    $parent=[IO.Path]::GetDirectoryName($Destination)
    for($dir=$parent;$dir.Length -gt 3;$dir=[IO.Path]::GetDirectoryName($dir)){
        if(![IO.Directory]::Exists($dir) -or ([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint)){
            throw 'Use an existing local directory without links or junctions.'
        }
    }
    if([IO.File]::Exists($Destination) -or [IO.Directory]::Exists($Destination)){throw 'The download destination already exists.'}
    $temp=[IO.Path]::Combine($parent,('.vivi-'+[guid]::NewGuid().ToString('N')+'.partial'))
    $stream=[IO.File]::Open($temp,'CreateNew','ReadWrite','None')
    try {
        $result=Invoke-ViviTransfer $verified.Url $verified.Size $stream
        if($result -ne 200 -or $stream.Length -ne $verified.Size){throw 'Downloaded package size differs from the signed manifest.'}
        $stream.Flush($true)
        $stream.Position=0
        $sha=[Security.Cryptography.SHA256]::Create()
        try {$actual=[Convert]::ToHexString($sha.ComputeHash($stream))}
        finally {$sha.Dispose()}
        if($actual -cne $verified.Hash){throw 'Downloaded package failed SHA-256 verification.'}
        $stream.Position=0
        $header=[byte[]]::new(4)
        if($stream.Read($header,0,4) -ne 4 -or [Convert]::ToHexString($header) -cne '504B0304'){
            throw 'The verified file is missing its ZIP header.'
        }
        $stream.Dispose()
        [IO.File]::Move($temp,$Destination,$false)
        $temp=$null
        return $Destination
    } finally {
        $stream.Dispose()
        if($temp){[IO.File]::Delete($temp)}
    }
}
