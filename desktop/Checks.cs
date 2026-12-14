#if QA
using System;
using System.IO;
using System.Diagnostics;
internal static class Checks{
    static int count;
    static void Good(bool test){if(!test)throw new Exception("Check failed "+(count+1));count++;}
    static void Reject(Action act,string text){
        try{act();}catch(Exception ex){if(ex.Message.IndexOf(text,StringComparison.OrdinalIgnoreCase)>=0){count++;return;}throw;}
        throw new Exception("Expected rejection "+text);
    }
    internal static int Run(string[] args,Setup window){
        if(args.Length!=2)return 64;
        string dir=args[0], source=args[1],player=Path.Combine(dir,"Profile"), install=Path.Combine(dir,"Application");
        Disk.Local(dir);
        Good(!Directory.Exists(dir));
        Directory.CreateDirectory(dir);
        window.Preview(dir,source);
        var bytes=Disk.Resource("Bundle");
        var sig=Disk.Resource("Signature");
        var manifest=Disk.Resource("Manifest");
        Package.Verify(bytes,manifest,sig);count++;
        bytes[40]^=1;
        Reject(()=>Package.Verify(bytes,manifest,sig),"damaged");
        sig[0]^=1;
        Reject(()=>Package.Verify(bytes,manifest,sig),"signature");
        var fixture=Path.Combine(dir,"Fixture");
        Directory.CreateDirectory(fixture);
        var title=Path.Combine(fixture,"Test.exe");
        File.Copy(System.Reflection.Assembly.GetExecutingAssembly().Location,title);
        var xml=Path.Combine(fixture,"MicrosoftGame.config");
        Reject(()=>Disk.CheckTitle(title),"MicrosoftGame.config");
        File.WriteAllText(xml,"<Game><TitleId>0</TitleId></Game>");
        Reject(()=>Disk.CheckTitle(title),"valid title ID");
        File.WriteAllText(xml,"<Game><TitleId>0123ABCD</TitleId></Game>");
        Good(Disk.CheckTitle(title)==title);
        Reject(()=>Disk.Destination(Path.Combine(fixture,"new"),title,source,player),"outside the title");
        var active=Path.Combine(dir,"Busy");
        Directory.CreateDirectory(active);File.WriteAllText(Path.Combine(active,"active.json"),"{}");
        Reject(()=>Package.Install(install,title,source,active,false),"previous session");
        Providers.Copy(source,null,Package.Inventory);count++;
        Package.Install(install,title,source,player,false);
        Good(File.Exists(Path.Combine(install,@"Launcher\Becca.png")));
        Good(File.Exists(Path.Combine(install,@"VIVI o7.exe")));
        Good(File.ReadAllText(Path.Combine(player,"Locations.json")).Contains("Test.exe"));
        Good(File.Exists(title) && File.ReadAllText(xml)=="<Game><TitleId>0123ABCD</TitleId></Game>");
        Good(Directory.GetFiles(Path.Combine(install,@"Runtime\shader-replace"),"*",SearchOption.AllDirectories).Length==243);
        Good(Directory.GetFiles(Path.Combine(install,"Runtime"),"*.dll",SearchOption.AllDirectories).Length==11);
        Reject(()=>Package.Install(install,title,source,player,false),"already exists");
        Reject(()=>Package.Install(Path.Combine(dir,"Another"),title,source,player,false),"profile already exists");
        Providers.Copy(Path.Combine(install,"Runtime"),null,Package.Inventory);count++;
        Console.WriteLine("PASS "+count+" setup checks, full read-only archive / folder, synthetic title, private destination. System PowerShell ready: "+Setup.PowerShellReady());
        return 0;
    }
}
#endif
