using System;
using System.IO;
using System.Linq;
using System.Text;
using System.ComponentModel;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using System.Security.Cryptography;
using System.Web.Script.Serialization;
using System.Text.RegularExpressions;
using System.Xml;
using System.Globalization;
using System.Collections;

internal static class Player {
    sealed class Lifetime {
        const string K = "kernel32.dll";
        [StructLayout(LayoutKind.Sequential)] struct Startup {
            internal int size;
            internal IntPtr reserved, desktop, title;
            internal int x,y,width,height,cols,rows,fill,flags;
            internal short show,extra;
            internal IntPtr bytes,stdin,stdout,stderr,attributes;
        }
        [StructLayout(LayoutKind.Sequential)] struct ProcessInfo {
            internal IntPtr process, thread;
            internal uint pid, tid;
        }
        [StructLayout(LayoutKind.Sequential)] struct JobInfo {
            internal long user,kernel,periodUser,periodKernel;
            internal uint faults,count,active,ended;
        }
        [DllImport(K, CharSet=CharSet.Unicode, ExactSpelling=true, SetLastError=true)]
        static extern SafeFileHandle CreateJobObjectW(IntPtr attrs,string name);
        [DllImport(K, SetLastError=true)]
        static extern bool QueryInformationJobObject(SafeFileHandle job,int kind,out JobInfo info,int size,IntPtr returned);
        [DllImport(K, SetLastError=true)]
        static extern bool InitializeProcThreadAttributeList(IntPtr list,int count,int flags,ref IntPtr bytes);
        [DllImport(K, SetLastError=true)]
        static extern bool UpdateProcThreadAttribute(IntPtr list,int flags,IntPtr key,IntPtr value,IntPtr bytes,IntPtr old,IntPtr ret);
        [DllImport(K)] static extern void DeleteProcThreadAttributeList(IntPtr list);
        [DllImport(K, CharSet=CharSet.Unicode, ExactSpelling=true, SetLastError=true)]
        static extern bool CreateProcessW(string exe,StringBuilder cmd,IntPtr processAttr,IntPtr threadAttr,
            bool inherit,int flags,IntPtr env,string cwd,ref Startup startup,out ProcessInfo child);
        [DllImport(K, SetLastError=true)] static extern uint WaitForSingleObject(IntPtr process,uint duration);
        [DllImport(K, SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr process,out uint code);
        [DllImport(K)] static extern bool CloseHandle(IntPtr handle);
        static void Check(bool ok){if(!ok)throw new Win32Exception(Marshal.GetLastWin32Error());}
        public bool Started {get;private set;}
        public bool Retired {get;private set;}
        public uint Pid {get;private set;}
        public uint Run(string exe,string title,string log,string jobName,bool seriesX,bool measuredPool,IDictionary<string,string> vars, Action started) {
            if(Started)throw new InvalidOperationException("This session was already started.");
            using(var job=CreateJobObjectW(IntPtr.Zero,jobName)){
            Check(!job.IsInvalid && Marshal.GetLastWin32Error()!=183);
            using(var stdin=new FileStream(log+".empty",FileMode.CreateNew,FileAccess.ReadWrite,
                FileShare.Read | FileShare.Inheritable,1,FileOptions.DeleteOnClose))
            using(var output=new FileStream(log,FileMode.CreateNew,FileAccess.Write,FileShare.Read | FileShare.Inheritable)){
            var env=string.Join("\0",vars.OrderBy(v=>v.Key,StringComparer.OrdinalIgnoreCase)
                .Select(kv=>kv.Key+"="+kv.Value))+"\0\0";
            IntPtr n=IntPtr.Zero;
            InitializeProcThreadAttributeList(IntPtr.Zero,2,0,ref n);
            Check(n!=IntPtr.Zero);
            var si=new Startup{size=Marshal.SizeOf<Startup>(),flags=0x100,stdin=stdin.SafeFileHandle.DangerousGetHandle(),
                stdout=output.SafeFileHandle.DangerousGetHandle(),stderr=output.SafeFileHandle.DangerousGetHandle()};
            si.attributes=Marshal.AllocHGlobal(n);
            var values=Marshal.AllocHGlobal(3*IntPtr.Size);
            var block=Marshal.StringToHGlobalUni(env);
            var child=new ProcessInfo();
            bool initialized=false;
            try {
                Check(InitializeProcThreadAttributeList(si.attributes,2,0,ref n));
                initialized=true;
                Marshal.WriteIntPtr(values,si.stdin);
                Marshal.WriteIntPtr(values,IntPtr.Size,si.stdout);
                Marshal.WriteIntPtr(values,2*IntPtr.Size,job.DangerousGetHandle());
                Check(UpdateProcThreadAttribute(si.attributes,0,(IntPtr)0x20002,values,(IntPtr)(2*IntPtr.Size),IntPtr.Zero,IntPtr.Zero));
                Check(UpdateProcThreadAttribute(si.attributes,0,(IntPtr)0x2000d,values+2*IntPtr.Size,(IntPtr)IntPtr.Size,IntPtr.Zero,IntPtr.Zero));
                // Only fixed command tokens leave the guard, never the stored option text.
                var cmd=new StringBuilder("\""+exe+"\" run \""+title+"\" --execute --console "+
                    (seriesX ? "series-x" : "series-s"));
                if(measuredPool)cmd.Append(" --stream-budget 3977");
                Check(CreateProcessW(exe,cmd,IntPtr.Zero,IntPtr.Zero,true,0x08080400,block,Path.GetDirectoryName(exe),ref si,out child));
                Started=true;
                Pid=child.pid;
                try { if(started!=null) started(); } catch(Exception) { /* A failed tray update must not abandon the job. */ }
                uint exit; JobInfo info;
                Check(WaitForSingleObject(child.process,uint.MaxValue)==0);
                Check(GetExitCodeProcess(child.process,out exit));
                for(;;){
                    Check(QueryInformationJobObject(job,1,out info,Marshal.SizeOf<JobInfo>(),IntPtr.Zero));
                    if(info.active==0 && info.count>0){Retired=true;return exit;}
                    System.Threading.Thread.Sleep(250);
                }
            } finally {
                if(child.thread!=IntPtr.Zero)CloseHandle(child.thread);
                if(child.process!=IntPtr.Zero)CloseHandle(child.process);
                if(initialized)DeleteProcThreadAttributeList(si.attributes);
                Marshal.FreeHGlobal(si.attributes);
                Marshal.FreeHGlobal(values);
                Marshal.FreeHGlobal(block);
            }
            }}
        }
    }

    static void Require(bool ok) {
        if(!ok) throw new InvalidDataException("VIVI launch inputs changed. Reopen the launcher and verify your settings and files.");
    }
    static string Local(string path) {
        Require(Regex.IsMatch(path, @"\A[A-Za-z]:\\[^:*?""<>|\x00-\x1F]+\z") && Path.GetFullPath(path)==path);
        var type=new DriveInfo(path.Substring(0,3)).DriveType;
        Require(type==DriveType.Fixed || type==DriveType.Removable);
        for(string p=path;p.Length>3;p=Path.GetDirectoryName(p)) {
            Require(!p.EndsWith(".") && !p.EndsWith(" "));
            if(File.Exists(p)||Directory.Exists(p)) Require((File.GetAttributes(p)&FileAttributes.ReparsePoint)==0);
        }
        return path;
    }
    sealed class Inputs : IDisposable {
        readonly List<FileStream> open = new List<FileStream>();
        public FileStream Bind(string path,string digest,long limit) {
            var f=new FileStream(Local(path),FileMode.Open,FileAccess.Read,FileShare.Read);
            open.Add(f);
            Require(f.Length>0 && f.Length<=limit);
            using(var sha=SHA256.Create()) Require(BitConverter.ToString(sha.ComputeHash(f)).Replace("-","")==digest);
            f.Position=0;
            return f;
        }
        public string Read(string path,string digest,int limit) {
            var input=Bind(path,digest,limit);
            using(var r=new StreamReader(input,Encoding.UTF8,true,4096,true)) return r.ReadToEnd();
        }
        public void Dispose(){foreach(var f in open) f.Dispose();open.Clear();}
    }
    // Resolve the model and output separately. Both model profiles support
    // these three 16:9 startup sizes and share the same local title storage.
    internal static bool SeriesX(string model) {
        Require(model=="series-s" || model=="series-x");
        return model=="series-x";
    }
    internal static string OutputMode(string output) {
        Require(output=="1080p" || output=="1440p" || output=="2160p");
        return output;
    }
    // External code is opt-in for Play only. Order ranks existing base names,
    // never paths. No loader or search path is added by this launcher.
    internal static void ApplyExtras(Dictionary<string,string> vars, bool prepare, string mods, string order, string weather) {
        Require(mods=="off" || mods=="on");
        Require(weather=="default" || weather=="off" || weather=="on");
        Require(order!=null && order.Length<=16000);
        if(order.Length!=0){
            var names=order.Split('|');
            Require(names.Length<=512);
            var seen=new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach(string name in names){
                Require(name.Length<=200 && name.All(c=>c>=' ' && c<='~') &&
                    Regex.IsMatch(name,@"\A[^<>:""/\\|?*]+\.(dll|asi)\z",RegexOptions.IgnoreCase|RegexOptions.CultureInvariant)
                    && seen.Add(name));
            }
        }
        if(prepare || mods=="off")vars["LARP_NO_MODS"]="1";
        else if(order.Length!=0)vars["LARP_MOD_ORDER"]=order;
        if(!prepare && weather=="on")vars["LARP_LOG"]+=",larp_hle::weather=info";
    }
    static Dictionary<string,string> Variables(string root,Dictionary<string,string> s,bool prepare) {
        var vars=new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
        foreach(DictionaryEntry item in Environment.GetEnvironmentVariables()){
            string key=(string)item.Key;
            if(!Regex.IsMatch(key,@"^(LARP_|DARNER_|SCARLETT_|VIVI_|RUST_LOG$)",RegexOptions.IgnoreCase|RegexOptions.CultureInvariant))
                vars[key]=(string)item.Value;
        }
        string fg=s["frame_generation"], generator=s["frame_generator"], up=s["upscaler"];
        Require(Regex.IsMatch(fg,@"\A(off|[2-6]x)\z") && Regex.IsMatch(generator,@"\A(fsr|dlss|mvfg|ditto)\z"));
        Require((generator!="fsr" && generator!="ditto") || fg=="2x" || fg=="off");
        Require(up=="fsr" || up=="dlss");
        foreach(string axis in new[]{"x","y"}){
            string v=s["panel_"+axis];
            Require(Regex.IsMatch(v,@"\A(0|[1-9][0-9]{0,2}|1000)\z"));
            vars["LARP_PANEL_"+axis.ToUpperInvariant()]=v;
        }
        vars["LARP_UPSCALER"]=up;
        if(up=="dlss")vars["LARP_DLSS_PRESET"]="K";
        vars["LARP_FRAME_GENERATION"]=fg;
        if(fg!="off")vars["LARP_FRAME_GENERATOR"]=generator;
        vars["LARP_DATA_DIR"]=Path.Combine(root,"data");
        vars["LARP_CACHE_DIR"]=Local(Path.Combine(root,"cache"));
        vars["LARP_LOG"]="warn,larp_gpu::host=info,larp_gpu::dlss=info,larp_gpu::dlssfg=info,larp_gpu::ffx=info";
        vars["LARP_SESSION_WATCH"]="0";
        vars["LARP_DSP_DRY_CONVOLUTION"]="1";
        vars["LARP_RESOLUTION"]=OutputMode(s["output_mode"]);
        vars["LARP_BORDERLESS_EXACT"]="1";
        // Match the 559 shader switches in preparation and play. All writable
        // data belongs to the current player. No prebuilt cache or session script.
        vars["LARP_DIRECT_CONSTANTS"]="0";
        vars["LARP_FP16_FULL"]="1";
        vars["LARP_RT_INDEX_REUSE"]="1";
        vars["LARP_MESH_CAPACITY"]="1";
        vars["LARP_RT_FAST_TRACE"]="1";
        vars["LARP_ASYNC_PIPELINES"]="1";
        vars["LARP_KEEP_DRAWN_PIPELINES"]="1";
        vars["LARP_SEND_AS_PREPARED"]="1";
        vars["LARP_MFG_UNLOCKER"]="0";
        vars["LARP_FG_BACKEND"]="ngx";
        vars["LARP_CROWD_DENSITY"]="0.75";
        vars["LARP_TRAFFIC_DENSITY"]="0.75";
        // Both preparation and play start with an isolated environment.
        // The translator checks hardware and the exact two eligible shapes.
        vars["VIVI_COMPUTE"]="heavy";
        vars["LARP_GPU_TIMING"]="0";
        vars["LARP_D3D12_DRED"]="0";
        vars["LARP_CARD_TIMES"]="0";
        vars["LARP_TIMING_FOCUS"]="0";
        ApplyExtras(vars,prepare,s["external_mods"],s["mod_order"],s["weather_fix"]);
        return vars;
    }
    static string Profile(FileStream manifest) {
        var doc=new XmlDocument { XmlResolver=null };
        using(var xml=XmlReader.Create(manifest,new XmlReaderSettings { DtdProcessing=DtdProcessing.Prohibit,XmlResolver=null }))
            doc.Load(xml);
        var ids=doc.SelectNodes("/*[name()='Game']/*[name()='TitleId']");
        Require(ids.Count==1);
        string id=ids[0].InnerText.Trim().ToUpperInvariant().PadLeft(8,'0');
        Require(Regex.IsMatch(id,@"\A[0-9A-F]{8}\z") && id!="00000000");
        return id;
    }
    static void Inventory(Inputs files,string bin) {
        string map=Path.Combine(AppDomain.CurrentDomain.BaseDirectory,@"Launcher\RuntimeFiles.txt");
        string text=files.Read(map,"5C70E25EEF4B119635B1C85DBB46D4ECEB0E83BA3A9904C8D683A5218B3AA631",131072);
        foreach(string row in text.Split(new[]{'\r','\n'},StringSplitOptions.RemoveEmptyEntries)){
            var parts=row.Split(' ');
            long n=long.Parse(parts[1], CultureInfo.InvariantCulture);
            Require(files.Bind(Path.Combine(bin,parts[2].Replace('/','\\')),parts[0],n).Length==n);
        }
    }

    public static int Run(string json,string expectedRuntimeHash,Action started) {
        string ignored;
        return Run(json,expectedRuntimeHash,started,out ignored);
    }

    // The return UI may merge F10 changes only while these exact INIs remain
    // current. Missing or unreadable settings must never prevent retirement.
    static string EndDigest(string path) {
        try {
            using(var input=File.OpenRead(Local(path)))
            using(var sha=SHA256.Create()) {
                if(input.Length==0 || input.Length>524288)return null;
                return BitConverter.ToString(sha.ComputeHash(input)).Replace("-","");
            }
        } catch(IOException) { return null; }
          catch(UnauthorizedAccessException) { return null; }
          catch(InvalidDataException) { return null; }
    }
    public static int Run(string json,string expectedRuntimeHash,Action started,out string returnId) {
        return Run(json,expectedRuntimeHash,started,false,out returnId);
    }
    public static int Run(string json,string expectedRuntimeHash,Action started,bool prepare,out string returnId) {
        returnId=null;
        string root=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"VIVI o7 Preview\Player");
#if QA
        root=Environment.GetEnvironmentVariable("VIVI_QA_PLAYER_ROOT");
        Require(!String.IsNullOrEmpty(root));
#endif
        Require(Environment.Is64BitProcess && json!=null && json.Length<=4096);
        // The receipt includes the validated preferences and extra Job metadata.
        var codec=new JavaScriptSerializer { MaxJsonLength=262144,RecursionLimit=4 };
        string claim=Local(Path.Combine(root,"active.json"));
        using(var gate=new FileStream(Local(Path.Combine(root,"play.lock")),FileMode.Open,FileAccess.ReadWrite,FileShare.None))
        using(var files=new Inputs())
        using(var writable=new Inputs()){
            Require(!File.Exists(claim) && gate.Length==32);
            byte[] ticket=new byte[32];
            Require(gate.Read(ticket,0,32)==32);
            using(var sha=SHA256.Create()) Require(ticket.SequenceEqual(sha.ComputeHash(Encoding.UTF8.GetBytes(json))));
            gate.SetLength(0);
            gate.Flush(true);
            var p=codec.Deserialize<Dictionary<string,string>>(json);
            // A handoff cannot be replayed with a different tray verb.
            Require(prepare == p.ContainsKey("prepare"));
            if(prepare)Require(p["prepare"]=="1" && Regex.IsMatch(p["nonce"],@"\A[0-9a-f]{32}\z"));
            var options=codec.Deserialize<Dictionary<string,string>>(writable.Read(Path.Combine(root,"Preferences.json"),p["settings"],65536));
            var paths=codec.Deserialize<Dictionary<string,string>>(writable.Read(Path.Combine(root,"Locations.json"),p["locations"],8192));
            bool seriesX=SeriesX(options["console_mode"]);
            string pool;
            if(!options.TryGetValue("stream_pool",out pool))pool="auto";
            Require(pool=="auto" || pool=="3977");
            var vars=Variables(root,options,prepare);
            if(prepare){
                // Keep the same shader/cache identity as Play. Blob storage is
                // already on, and async miss policy is only for gameplay.
                vars["LARP_PRELOAD"]="1";
                vars["LARP_LOG"]+=",larp_gpu::pipeline=info";
                vars["LARP_DATA_DIR"]=Local(Path.Combine(root,"preparation","profiles",p["nonce"]));
            }
            string exe=paths["runtime"], title=paths["title"];
            Require(String.Equals(Path.GetFileName(exe),"larp.exe",StringComparison.OrdinalIgnoreCase));
            Require(!String.Equals(exe,title,StringComparison.OrdinalIgnoreCase) && title.EndsWith(".exe",StringComparison.OrdinalIgnoreCase));
            files.Bind(exe,expectedRuntimeHash,long.MaxValue);
            files.Bind(title,p["title"],long.MaxValue);
            string id=Profile(files.Bind(Path.Combine(Path.GetDirectoryName(title),"MicrosoftGame.config"),p["manifest"],2097152));
            string bin=Path.GetDirectoryName(exe);
            Inventory(files,bin);
            vars["LARP_SHADER_REPLACE"]=Path.Combine(bin,"shader-replace");
            vars["LARP_DLSS_PATH"]=Path.Combine(bin,"dlss");
            vars["LARP_FSR_PATH"]=Path.Combine(bin,"fsr");
            if(options["frame_generation"]!="off" && options["frame_generator"]=="ditto"){
                files.Bind(Path.Combine(bin,@"dittosr\amd_fidelityfx_dx12.dll"),p["ditto"],536870912);
                files.Bind(Path.Combine(bin,@"dittosr\dittosr.ini"),p["dittoIni"],524288);
            }
            string profile=Local(Path.Combine(vars["LARP_DATA_DIR"],id));
            writable.Bind(Path.Combine(profile,"settings.ini"),p["picture"],524288);
            writable.Bind(Path.Combine(profile,"menu_style.ini"),p["menu"],524288);
            if(prepare){
                Require(Directory.EnumerateFileSystemEntries(vars["LARP_DATA_DIR"]).Take(2).Count()==1);
                Require(Directory.EnumerateFileSystemEntries(profile).Take(3).Count()==2);
            }
            string run=Guid.NewGuid().ToString("N"), job=@"Local\VIVI-o7-"+run;
            string stamp=DateTime.UtcNow.ToString("yyyyMMdd-HHmmssfff",CultureInfo.InvariantCulture);
            string log=Local(Path.Combine(root,prepare?"preparation":"logs",stamp+"-"+run));
            var meta=new Dictionary<string,object>{{"job",job},{"profile",id},{"runtime_sha256",expectedRuntimeHash},
                {"settings_sha256",p["settings"]},{"locations_sha256",p["locations"]},
                {"picture_sha256",p["picture"]},{"menu_sha256",p["menu"]},
                {"started_utc",stamp},{"settings",options}};
            if(prepare)meta["prepare"]=true;
            var owner=new Lifetime();
            uint code=0;
            using(var marker=new FileStream(claim,FileMode.CreateNew,FileAccess.Write,FileShare.Read)){
                byte[] b=Encoding.UTF8.GetBytes(codec.Serialize(meta));
                marker.Write(b,0,b.Length);
                marker.Flush(true);
            }
            try {
                code=owner.Run(exe,title,log+".log",job,seriesX,pool=="3977",vars,delegate {
                    writable.Dispose();
                    if(started!=null)started();
                });
                return unchecked((int)code);
            } finally {
                // Uncertain retirement leaves the claim in place.
                if(!owner.Started || owner.Retired){
                    meta["process_id"]=owner.Pid;
                    meta["retired"]=owner.Retired;
                    if(owner.Retired){
                        meta["exit_code"]=code;
                        if(code==0 && !prepare){
                            meta["end_picture"]=EndDigest(Path.Combine(profile,"settings.ini"));
                            meta["end_menu"]=EndDigest(Path.Combine(profile,"menu_style.ini"));
                        }
                    }
                    File.WriteAllText(Local(claim),codec.Serialize(meta));
                    File.Move(claim,Local(log+".json"));
                    if(owner.Retired)returnId=stamp+"-"+run;
                }
            }
        }
    }
}
