// The UI exits before the session takes ownership. Keep only a native-handle
// wait and a Windows message pump here, with no timer or log polling.
using System;
using System.IO;
using System.Diagnostics;
using System.Windows.Forms;
using System.Drawing;
using System.Text;
using System.Threading;
using System.Security.Cryptography;
using System.Reflection;

[assembly: AssemblyTitle("VIVI o7")]
[assembly: AssemblyProduct("VIVI o7")]
[assembly: AssemblyDescription("VIVI o7 launcher and session tray")]
[assembly: AssemblyVersion("1.3.1.0")]

internal static class Vivi {
    const string UiHash = "2B0357DCC7DA65915E2C806F82A8069B2C23A079CEC1E3FAAA8CA7DDE7603986";
    static readonly string Here = AppDomain.CurrentDomain.BaseDirectory;
    static readonly string Script = Path.Combine(Here, "Launcher", "VIVI.ps1");
    static string Engine;

    static void Warn(string message) {
#if QA
        Console.Error.WriteLine(message);
#else
        MessageBox.Show(message.Substring(0,Math.Min(1200,message.Length)), "VIVI o7", MessageBoxButtons.OK,MessageBoxIcon.Warning);
#endif
    }
    static string InvokeScript(string options,Action<int> preparationExit=null) {
        using(var f=File.OpenRead(Script))
        using(var hash=SHA256.Create()) {
            if(BitConverter.ToString(hash.ComputeHash(f)).Replace("-","")!=UiHash)
                throw new InvalidDataException("The launcher script has changed. Verify the installation.");
            var start=new ProcessStartInfo(Engine,"-NoLogo -NoProfile -NonInteractive -STA -File \""+Script+"\""+options) {
                WorkingDirectory=Here, UseShellExecute=false, CreateNoWindow=true,
                WindowStyle=ProcessWindowStyle.Hidden, RedirectStandardError=true, RedirectStandardOutput=true,
                StandardErrorEncoding=Encoding.UTF8, StandardOutputEncoding=Encoding.UTF8
            };
            using(var p=Process.Start(start)) {
                var error=p.StandardError.ReadToEndAsync();
                var output=p.StandardOutput.ReadToEndAsync();
                p.WaitForExit();
                if(preparationExit!=null) preparationExit(p.ExitCode);
                else if(p.ExitCode!=0) throw new InvalidOperationException(String.IsNullOrWhiteSpace(error.Result)
                    ? "The launcher stopped with code "+p.ExitCode+"." : error.Result);
                return output.Result.Trim();
            }
        }
    }
    static bool Preparing(string plan) {
        return plan.StartsWith("VIVI-PREPARE ",StringComparison.Ordinal);
    }
    static int Session(string plan, Action started, out string returnId) {
        returnId=null;
        bool prepare=Preparing(plan);
        string tag=prepare?"VIVI-PREPARE ":"VIVI-PLAYER ";
        if(plan.Length>131072 || !plan.StartsWith(tag,StringComparison.Ordinal))
            throw new InvalidDataException("The session handoff is invalid.");
        var json=new UTF8Encoding(false,true).GetString(Convert.FromBase64String(plan.Substring(tag.Length)));
        return Player.Run(json,"F09CF12C8EAAB53F50676B213A389DF9531E506545F35340ACF10F517D7D1D63",started,prepare,out returnId);
    }
    static int Tray(string plan, out string returnId) {
        int result=1;
        bool prepare=Preparing(plan);
        string completed=null;
        Exception failure=null;
        using(var owner=new Control())
        using(var menu=new ContextMenuStrip())
        using(var icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath))
        using(var tray=new NotifyIcon()) {
            var handle=owner.Handle;
            var status=menu.Items.Add(prepare?"VIVI o7   /   Checking shader cache":"VIVI o7   /   Preparing");
            status.Enabled=false;
            menu.Items.Add(new ToolStripSeparator());
            string folder=LogFolder(plan);
            menu.Items.Add("Open logs folder",null,delegate {
                try {
                    if(!Directory.Exists(folder)) throw new DirectoryNotFoundException("No session logs yet.");
                    Process.Start(new ProcessStartInfo(folder) { UseShellExecute=true });
                } catch(Exception e) { Warn(e.Message); }
            });
            menu.Items.Add("Hide icon for this session",null,delegate { tray.Visible=false; });
            tray.Icon=icon;
            tray.ContextMenuStrip=menu;
            tray.Text=prepare?"VIVI o7  |  Checking shader cache":"VIVI o7  |  Preparing session";
            tray.Visible=true;
            // No Exit command. Dropping a live guard can terminate its children.
            Action started=delegate {
                owner.BeginInvoke((Action)delegate {
                    status.Text=prepare?"VIVI o7   /   Preparing shaders":"VIVI o7   /   Session active";
                    tray.Text=prepare?"VIVI o7  |  Preparing shaders":"VIVI o7  |  Session active";
                });
            };
            var worker=new Thread(delegate() {
                try { result=Session(plan,started,out completed); }
                catch(Exception e) { failure=e; }
                finally {
                    try { owner.BeginInvoke((Action)Application.ExitThread); }
                    catch(InvalidOperationException) { }
                }
            });
            worker.Name="VIVI session";
            worker.Start();
            try { Application.Run(); }
            finally { tray.Visible=false; worker.Join(); }
        }
        if(failure!=null) throw failure;
        if(result!=0 && (!prepare || String.IsNullOrEmpty(completed)))
            Warn("The runtime closed with code "+result+". Check the session logs in "+LogFolder(plan)+".");
        returnId=completed;
        return result;
    }
    static string LogFolder(string plan) {
        string root=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"VIVI o7 Preview\Player");
        return Path.Combine(root,Preparing(plan)?"preparation":"logs");
    }
    [STAThread]
    static int Main(string[] args) {
        bool check=args.Length==1 && args[0]=="--check";
        bool preview=args.Length==1 && args[0]=="--preview";
        if(args.Length!=0 && !check && !preview) return 64;
        try {
            Engine=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),"PowerShell","7","pwsh.exe");
#if QA
            Engine=Environment.GetEnvironmentVariable("VIVI_QA_ENGINE");
#endif
            if(!File.Exists(Engine)) throw new FileNotFoundException("Install PowerShell 7.2 or newer before opening VIVI.");
            string options=check?" -Check":"";
            if(preview) {
                var dir=Path.Combine(Here,"Launcher","Preview");
                Directory.CreateDirectory(dir);
                options=" -Preview \""+dir+"\"";
            }
            if(preview || check) { Console.WriteLine(InvokeScript(options)); return 0; }
            // No UI held during play. Only a new, explicit click issues a new ticket.
            // Wait for the guard, final receipts and tray cleanup before reading results.
            while(true) {
                var output=InvokeScript(options);
                if(String.IsNullOrWhiteSpace(output)) return 0;
                string id;
                int code=Tray(output,out id);
                bool prepare=Preparing(output);
                if(String.IsNullOrEmpty(id) || (code!=0 && !prepare)) return code;
                if(!System.Text.RegularExpressions.Regex.IsMatch(id,@"\A[0-9]{8}-[0-9]{9}-[0-9a-f]{32}\z"))
                    throw new InvalidDataException("The completed session could not be identified.");
                options=(prepare?" -AfterPrepare":" -AfterPlay")+" -ReturnId "+id;
                if(prepare && code!=0) options+=" -SessionFailed";
            }
        } catch(Exception e) {
            if(check || preview) Console.Error.WriteLine(e.Message);
            else Warn(e.Message);
            return 1;
        }
    }
}
