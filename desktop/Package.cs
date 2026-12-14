// Windows x64 setup. Treat title files as read-only inputs. Never start the title.
using System;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Diagnostics;
using System.Reflection;
using System.Security.Cryptography;
using System.Xml;
using System.Text.RegularExpressions;
using System.Collections.Generic;
using System.Web.Script.Serialization;
using Microsoft.Win32;
[assembly: AssemblyTitle("VIVI o7 Setup")]
[assembly: AssemblyDescription("VIVI o7 Player setup for Windows x64")]
[assembly: AssemblyVersion("1.3.1.0")]

internal static class Disk {
    public static void Require(bool ok,string message){ if(!ok) throw new InvalidDataException(message); }
    public static void Local(string path) {
        Require(!string.IsNullOrWhiteSpace(path) && Regex.IsMatch(path,@"\A[A-Za-z]:\\") &&
            path.IndexOf(':',2)<0 && String.Equals(Path.GetFullPath(path),path,StringComparison.OrdinalIgnoreCase),
            "Choose a complete local path.");
        var d=new DriveInfo(Path.GetPathRoot(path));
        Require(d.DriveType==DriveType.Fixed || d.DriveType==DriveType.Removable,"Choose a local drive.");
        for(string n=path;!String.IsNullOrEmpty(n);n=Path.GetDirectoryName(n)){
            Require(n.Length<=3 || !n.EndsWith(" ") && !n.EndsWith("."),"Use a standard folder name.");
            try {Require((File.GetAttributes(n)&FileAttributes.ReparsePoint)==0,"Choose a folder without links or junctions.");}
            catch(FileNotFoundException){} catch(DirectoryNotFoundException){}
        }
    }
    public static bool Inside(string child,string root){
        return (child.TrimEnd('\\')+"\\").StartsWith(root.TrimEnd('\\')+"\\",StringComparison.OrdinalIgnoreCase);
    }
    public static string Digest(Stream s) {
        using (var sha=SHA256.Create())return BitConverter.ToString(sha.ComputeHash(s)).Replace("-","");
    }
    public static byte[] Resource(string id){
        using(var s=Assembly.GetExecutingAssembly().GetManifestResourceStream(id)){
            Require(s!=null && s.Length<=128L*1024*1024,"Missing setup component. Get a fresh copy of Setup.");
            using(var m=new MemoryStream()){s.CopyTo(m);return m.ToArray();}
        }
    }
    public static string Text(string id){return Encoding.UTF8.GetString(Resource(id)).TrimStart('\uFEFF');}
    public static string CheckTitle(string file) {
        Local(file);
        var name=Path.GetFileName(file);
        Require(name.EndsWith(".exe",StringComparison.OrdinalIgnoreCase) &&
          !String.Equals(name,"larp.exe",StringComparison.OrdinalIgnoreCase) &&
          !name.StartsWith("VIVI",StringComparison.OrdinalIgnoreCase),"Choose your title executable, separate from VIVI.");
        using(var r=new BinaryReader(File.OpenRead(file))){
            string err="Choose a local Windows x64 executable.";
            Require(r.BaseStream.Length>128 && r.ReadUInt16()==0x5a4d,err);
            r.BaseStream.Position=60;
            int offset=r.ReadInt32();
            Require(offset>=64 && offset<=r.BaseStream.Length-26,err);
            r.BaseStream.Position=offset;
            Require(r.ReadUInt32()==0x4550 && r.ReadUInt16()==0x8664,err);
            r.BaseStream.Position=offset+22;
            Require((r.ReadUInt16()&0x2002)==2 && r.ReadUInt16()==0x20b,err);
        }
        string config=Path.Combine(Path.GetDirectoryName(file),"MicrosoftGame.config");
        Local(config);
        Require(File.Exists(config) && new FileInfo(config).Length<=2097152,
            "Select the executable beside a valid MicrosoftGame.config in your unpacked folder.");
        var doc=new XmlDocument {XmlResolver=null};
        var settings=new XmlReaderSettings {DtdProcessing=DtdProcessing.Prohibit,XmlResolver=null,MaxCharactersInDocument=2097152};
        using(var stream=File.OpenRead(config))
        using(var reader=XmlReader.Create(stream,settings))doc.Load(reader);
        var ids=doc.SelectNodes("/*[name()='Game']/*[name()='TitleId']");
        Require(ids.Count==1 && Regex.IsMatch(ids[0].InnerText.Trim(),@"\A(?!0+\z)[A-Fa-f0-9]{1,8}\z"),"The local manifest needs a single valid title ID.");
        return file;
    }
    public static void Destination(string path,string title,string source,string player){
        Local(path); Local(player);
        Require(!Directory.Exists(path) && !File.Exists(path),"Choose a different parent folder. The destination already exists.");
        Require(path.Length<=148,"Choose a shorter destination path.");
        Require(!Inside(player,path) && !Inside(path,player),"Choose a location outside the player data folder.");
        if(!String.IsNullOrEmpty(title)){
            CheckTitle(title);
            Require(!Inside(path,Path.GetDirectoryName(title)),"Keep VIVI outside the title folder.");
        }
        if(Directory.Exists(source))Require(!Inside(path,source),"Keep VIVI outside your other runtime.");
        Require(new DriveInfo(Path.GetPathRoot(path)).AvailableFreeSpace>850L*1024*1024,
            "Allow at least 850 MiB of free space for the app and temporary installation files, plus room for the cache.");
    }
}
internal static class Package {
    static readonly string[] Files={"VIVI o7.exe","Launcher/VIVI.ps1","Launcher/Profile.ps1","Launcher/Portable.ps1",
        "Launcher/Window.xaml","Launcher/VIVI.ico","Launcher/Updates.ps1","Launcher/Install.ps1",
        "Launcher/RuntimeFiles.txt","Launcher/Becca.png","Runtime/larp.exe","Runtime/Shaders.zip","Getting started.md","LICENSE.txt"};
    public static string Inventory {get{return Disk.Text("Inventory");}}
    static readonly JavaScriptSerializer Json=new JavaScriptSerializer();
    public static void Verify(byte[] data,byte[] manifest,byte[] signature){
        using(var rsa=new RSACryptoServiceProvider(new CspParameters(24){Flags=CspProviderFlags.CreateEphemeralKey})){
            rsa.PersistKeyInCsp=false;
            rsa.ImportParameters(new RSAParameters{Modulus=Disk.Resource("Modulus"),Exponent=new byte[]{1,0,1}});
            Disk.Require(rsa.KeySize==3072 && signature.Length==384 &&
                rsa.VerifyData(manifest,CryptoConfig.MapNameToOID("SHA256"),signature),"The VIVI release signature is invalid.");
        }
        var props=Json.Deserialize<Dictionary<string,object>>(Encoding.UTF8.GetString(manifest));
        using(var s=new MemoryStream(data)) Disk.Require(props.Count==4 && (string)props["version"]=="1.3.1" &&
            (string)props["asset"]=="VIVI-o7-win-x64.zip" && Convert.ToInt64(props["size"])==data.Length &&
            String.Equals((string)props["sha256"],Disk.Digest(s),StringComparison.OrdinalIgnoreCase),
            "The VIVI release is incomplete or damaged.");
    }
    static void Write(ZipArchiveEntry e,string target){
        Disk.Local(target);
        Directory.CreateDirectory(Path.GetDirectoryName(target));
        using(var input=e.Open())
        using(var output=new FileStream(target,FileMode.CreateNew,FileAccess.Write,FileShare.None)){
            input.CopyTo(output);
            Disk.Require(output.Length==e.Length,"Incomplete installation file.");
        }
    }
    static void Unpack(string folder) {
        byte[] data=Disk.Resource("Bundle");
        Verify(data,Disk.Resource("Manifest"),Disk.Resource("Signature"));
        using(var zip=new ZipArchive(new MemoryStream(data),ZipArchiveMode.Read)){
            Disk.Require(zip.Entries.Count==Files.Length,"Unexpected application file count.");
            long remaining=512L*1024*1024;
            foreach(var name in Files){
                var e=zip.GetEntry(name);
                Disk.Require(e!=null && e.FullName==name && e.Length>0 && (remaining-=e.Length)>=0,"Bad application package.");
                Write(e,Path.Combine(folder,name.Replace('/','\\')));
            }
        }
        var inventory=File.ReadAllText(Path.Combine(folder,@"Launcher\RuntimeFiles.txt"));
        Disk.Require(inventory==Inventory,"The dependency list has changed.");
        var runtime=Path.Combine(folder,"Runtime");
        using(var shaders=ZipFile.OpenRead(Path.Combine(runtime,"Shaders.zip"))){
            int count=0;
            foreach(string row in inventory.Split(new[]{'\r','\n'},StringSplitOptions.RemoveEmptyEntries)){
                var p=row.Split(' ');
                if(p.Length!=3 || !p[2].StartsWith("shader-replace/",StringComparison.Ordinal))continue;
                Disk.Require(Regex.IsMatch(p[2],@"\Ashader-replace/(?:nvidia-od/)?(?:heap-2097152/)?[a-f0-9]{16}\.(?:compute|pixel|vertex|mesh)\.(?:dxil|views|interface)\z"),"Unexpected shader path.");
                var e=shaders.GetEntry(p[2]);
                Disk.Require(e!=null && e.Length==long.Parse(p[1]) && e.Length>0 && e.Length<=8*1024*1024,"Missing compiled replacement.");
                var target=Path.Combine(runtime,p[2].Replace('/','\\'));
                Write(e,target);
                using(var s=File.OpenRead(target))Disk.Require(Disk.Digest(s)==p[0],"Shader verification failed.");
                count++;
            }
            Disk.Require(count==243 && shaders.Entries.Count==count,"Incomplete shader pack.");
        }
    }
    public static string Install(string dest,string title,string source,string player,bool shortcut) {
        Disk.Destination(dest,title,source,player);
        string profile=Path.Combine(player,"Locations.json");
        string active=Path.Combine(player,"active.json"), lockFile=Path.Combine(player,"play.lock");
        Disk.Local(active); Disk.Local(lockFile); Disk.Local(profile);
        Directory.CreateDirectory(player);
        using(var guard=File.Open(lockFile,FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None)){
            Disk.Require(!File.Exists(active),"Finish or review the previous session before installing.");
            Disk.Require(String.IsNullOrEmpty(title) || !File.Exists(profile),
                "A player profile already exists. Choose the option to select your title later. The existing profile will be preserved.");
            string parent=Path.GetDirectoryName(dest);
            Directory.CreateDirectory(parent);
            string temp=Path.Combine(parent,".vivi-"+Guid.NewGuid().ToString("N"));
            Disk.Local(temp);
            Disk.Require(!Directory.Exists(temp),"Staging folder is in use.");
            Directory.CreateDirectory(temp);
            string note="Automatic updates are off by default.";
            try {
                Unpack(temp);
                Providers.Copy(source,Path.Combine(temp,"Runtime"),Inventory);
                Disk.Destination(dest,title,source,player);
                Directory.Move(temp,dest);
            }catch(Exception ex){
                throw new IOException(ex.Message+" Incomplete files are under "+temp+".",ex);
            }
            if(!String.IsNullOrEmpty(title)){
                try{
                    string tempProfile=Path.Combine(player,Guid.NewGuid().ToString("N")+".tmp");
                    using(var f=new StreamWriter(new FileStream(tempProfile,FileMode.CreateNew,FileAccess.Write,FileShare.None)))
                        f.Write(Json.Serialize(new {runtime=Path.Combine(dest,@"Runtime\larp.exe"),title=title}));
                    File.Move(tempProfile,profile);
                }catch{note="Select the executable under Your system when you open VIVI.";}
            }
            if(shortcut){
                try {
                    string path=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),"VIVI o7 Preview.lnk");
                    if(!File.Exists(path) && !Directory.Exists(path)){
                        dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
                        string tmp=Path.Combine(Path.GetDirectoryName(path),"VIVI-"+Guid.NewGuid().ToString("N")+".lnk");
                        dynamic link=shell.CreateShortcut(tmp);
                        link.TargetPath=Path.Combine(dest,"VIVI o7.exe");
                        link.WorkingDirectory=dest;
                        link.Save();
                        File.Move(tmp,path);
                    }else note+="\nYour existing desktop shortcut was left in place.";
                }catch{note+="\nOpen VIVI from its installation folder.";}
            }
            return note;
        }
    }
}
