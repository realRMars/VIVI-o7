using System;
using System.IO;
using System.Linq;
using System.Management;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Markup;
using System.Windows.Controls;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;
using System.Reflection;
using Forms=System.Windows.Forms;
using Microsoft.Win32;

internal class Setup {
    readonly Window win=(Window)XamlReader.Parse(Disk.Text("Layout"));
    readonly string[] panels={"SystemPage","KitPage","FilesPage","ReviewPage","DonePage"};
    readonly string[] stages={"System check","Support files","Your folders","Review","Finish"};
    readonly string[] headers={"Let’s get set up.","Bring the graphics stack.","Connect your files.","Ready to install?","VIVI is ready."};
    readonly string player=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"VIVI o7 Preview\Player");
    readonly Brush lime=(Brush)new BrushConverter().ConvertFromString("#CAFF00");
    int page;
    bool ok,busy,valid;
    CancellationTokenSource token;
    T Find<T>(string n) where T:class{return (T)win.FindName(n);}
    Button Btn(string n){return Find<Button>(n);}
    TextBlock Label(string n){return Find<TextBlock>(n);}
    TextBox Box(string n){return Find<TextBox>(n);}
    bool Mark(string n){return Find<CheckBox>(n).IsChecked==true;}
    string TitleFile {get{return Mark("Later")?"":Box("TitlePath").Text;}}
    string Dest {get{return Box("Destination").Text;}}
    string Kit {get{return Box("KitPath").Text;}}
    void Say(string msg,bool error=false){
        Label("Status").Text=msg;
        Label("Status").ToolTip=msg;
        Label("Status").Foreground=error?Brushes.LightSalmon:lime;
    }
    void Click(string name,Action fn){
        Btn(name).Click+=delegate{try{fn();}catch(Exception e){Say(e.Message,true);}};
    }
    void Link(string target){Process.Start(new ProcessStartInfo(target){UseShellExecute=true});}
    public Setup() {
        var bounds=SystemParameters.WorkArea;
        double ratio=Math.Min(1.0,Math.Min((bounds.Width-20)/890,(bounds.Height-20)/640));
        win.Width*=ratio;win.Height*=ratio;
        for(int i=0;i<stages.Length;i++){
            Find<StackPanel>("Steps").Children.Add(new TextBlock{Text="0"+(i+1)+"    "+stages[i],Margin=new Thickness(0,0,0,24),FontWeight=FontWeights.SemiBold,FontSize=14});
        }
        Box("Destination").Text=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"Programs\VIVI o7 Preview");
        Click("Exit",()=>{if(busy){if(token!=null)token.Cancel();}else win.Close();});
        win.Closing+=(s,e)=>{if(busy){e.Cancel=true;if(token!=null)token.Cancel();}};
        Click("Back",()=>{if(page>0 && page<4)Show(page-1);});
        Click("Next",()=>Next());
        Click("Scan",Scan);
        Click("GetShell",InstallPwsh);
        Click("GetVc",()=>Link("https://aka.ms/vc14/vc_redist.x64.exe"));
        Click("Origin",()=>Link("https://github.com/larpcity/larp/releases/tag/v1.3.1"));
        Click("Fetch",()=>CheckKit(null));
        Click("BrowseZip",()=>{
            var pick=new OpenFileDialog{Title="Choose the Windows FULL archive",Filter="Windows support archive|*.zip",CheckFileExists=true};
            if(pick.ShowDialog(win)==true)CheckKit(pick.FileName);
        });
        Click("BrowseBin",()=>Folder("Select the extracted Larp bin folder",p=>CheckKit(p)));
        Click("BrowseFolder",()=>Folder("Select a parent folder for VIVI o7",p=>{Box("Destination").Text=Path.Combine(p,"VIVI o7 Preview");Say("Setup creates a new folder.");}));
        Click("BrowseTitle",()=>{
            var pick=new OpenFileDialog{Title="Select your own local title",Filter="Local Windows executable|*.exe",CheckFileExists=true};
            if(pick.ShowDialog(win)==true){
                Box("TitlePath").Text=Disk.CheckTitle(pick.FileName);
                Find<CheckBox>("Later").IsChecked=false;
                Say("Executable and manifest found. Remaining content is checked at launch.");
            }
        });
        Find<CheckBox>("Later").Checked+=(s,e)=>{Btn("BrowseTitle").IsEnabled=false;Box("TitlePath").IsEnabled=false;};
        Find<CheckBox>("Later").Unchecked+=(s,e)=>{Btn("BrowseTitle").IsEnabled=true;Box("TitlePath").IsEnabled=true;};
        Click("ShowFolder",()=>Link(Dest));
        Click("Guide",()=>Process.Start(new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,"notepad.exe"),"\""+Path.Combine(Dest,"Getting started.md")+"\""){UseShellExecute=false}));
        Click("Open",()=>{Process.Start(new ProcessStartInfo(Path.Combine(Dest,"VIVI o7.exe")){UseShellExecute=false,WorkingDirectory=Dest});win.Close();});
        Show(0);
        win.ContentRendered+=delegate{Task.Run(()=>Gpu()).ContinueWith(t=>Label("Gpu").Text=t.Result,TaskScheduler.FromCurrentSynchronizationContext());};
    }
    void Folder(string description,Action<string> fn){
        using(var picker=new Forms.FolderBrowserDialog{Description=description,ShowNewFolderButton=false}){
            if(picker.ShowDialog()==Forms.DialogResult.OK)fn(picker.SelectedPath);
        }
    }
    public static string Gpu(){
        try{
            using(var search=new ManagementObjectSearcher("SELECT Name FROM Win32_VideoController")){
                search.Options.Timeout=TimeSpan.FromSeconds(4);
                using(var cards=search.Get()){
                    string gpu=String.Join("   /   ",cards.Cast<ManagementBaseObject>().Select(c=>(string)c["Name"]));
                    if(gpu.Length>0)return gpu;
                }
            }
        }catch{}
        return "Check your graphics adapter in Windows.";
    }
    public static bool PowerShellReady(){
        string ps=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),@"PowerShell\7\pwsh.exe");
        if(!File.Exists(ps))return false;
        var file=FileVersionInfo.GetVersionInfo(ps);
        return file.FileMajorPart==7 && file.FileMinorPart>=2;
    }
    void Scan(){
        var version=Registry.GetValue(@"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion","CurrentBuildNumber","");
        int build;
        bool os=Environment.Is64BitOperatingSystem && Int32.TryParse(Convert.ToString(version),out build) && build>=19041 &&
            Environment.GetEnvironmentVariable("PROCESSOR_ARCHITECTURE")=="AMD64";
        bool vc=new[]{"vcruntime140.dll","vcruntime140_1.dll","msvcp140.dll"}.All(x=>File.Exists(Path.Combine(Environment.SystemDirectory,x)));
        bool ps=PowerShellReady();
        ok=os && ps;
        Label("Os").Text=os?"Ready     Windows x64    /    build "+version:"Check     A current Windows x64 installation is required";
        Label("Shell").Text=ps?"Ready     PowerShell 7 x64":"Needed    PowerShell 7.2 or later, x64 MSI";
        Label("Vc").Text=vc?"Ready     Visual C++ v14 x64 libraries detected":"Included    Local Visual C++ x64 libraries come with the support files";
        Btn("GetShell").IsEnabled=!ps;
        Btn("GetVc").Content="Microsoft VC++   ↗";
        Btn("Next").IsEnabled=ok;
        Say(!os?"Check Windows version and architecture.":ps?"Ready to choose support files.":"Install PowerShell 7, then choose Check again.",!ok);
    }
    void InstallPwsh(){
        if(MessageBox.Show(win,"Use Windows Package Manager to install Microsoft PowerShell 7 x64 from its official source? If WinGet is missing, setup opens Microsoft’s guide. Choose the x64 MSI.","Install PowerShell 7",MessageBoxButton.OKCancel,MessageBoxImage.Question)!=MessageBoxResult.OK)return;
        try{
            string wg=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"Microsoft\WindowsApps\winget.exe");
            if(!File.Exists(wg))throw new FileNotFoundException();
            Process.Start(new ProcessStartInfo(wg,"install --exact --id Microsoft.PowerShell --source winget --installer-type wix --architecture x64"){UseShellExecute=true,WorkingDirectory=Environment.SystemDirectory});
            Say("Complete the Microsoft installer, then choose Check again.");
        }catch{Link("https://learn.microsoft.com/en-us/powershell/scripting/install/install-powershell-on-windows");}
    }
    void Show(int n){
        page=n;
        for(int i=0;i<stages.Length;i++){
            Find<StackPanel>(panels[i]).Visibility=i==page?Visibility.Visible:Visibility.Collapsed;
            var row=(TextBlock)Find<StackPanel>("Steps").Children[i];
            row.Foreground=i==n?lime:i<n?Brushes.White:Brushes.LightSlateGray;
        }
        Label("Kicker").Text="0"+(n+1)+"     /     "+stages[n].ToUpperInvariant();
        Label("Heading").Text=headers[n];
        Btn("Next").Content=n==3?"Install VIVI o7":n==4?"Finish":"Continue    →";
        Btn("Back").Visibility=n==0||n==4?Visibility.Hidden:Visibility.Visible;
        Btn("Exit").Visibility=n==4?Visibility.Hidden:Visibility.Visible;
        Btn("Next").IsEnabled=n!=1||valid;
        Say("");
        if(n==0)Scan();
        if(n==1)Say(valid?"Support files verified.":"Choose the original FULL release. Downloading is optional.");
        if(n==2 && File.Exists(Path.Combine(player,"Locations.json"))){
            Find<CheckBox>("Later").IsChecked=true;
            Say("Existing player profile detected. Keep the current selection and change it later in VIVI.");
        }
        if(n==3){
            Label("Summary").Text="App     "+Dest+"\nTitle    "+(TitleFile==""?"Choose later or keep existing":TitleFile)+
                "\nFiles    Signed release, VIVI shaders and 11 verified support libraries"+
                "\nDesktop shortcut    "+(Mark("Shortcut")?"Yes, if available":"No");
            Label("Summary").ToolTip=Label("Summary").Text;
            Say("Setup won’t start the title.");
        }
        if(n==4)Say("Installation verified.");
    }
    void Busy(bool value){
        busy=value;
        Find<Grid>("Pages").IsEnabled=!value;
        Btn("Next").IsEnabled=!value && (page!=1||valid);
        Btn("Back").IsEnabled=!value;
        Btn("Exit").IsEnabled=!value || token!=null;
        Btn("Exit").Content=value?"Stop download":"Cancel";
    }
    async void CheckKit(string path){
        valid=false;
        token=new CancellationTokenSource();
        Busy(true);
        Box("KitPath").Text="";
        var bar=Find<ProgressBar>("Bar");bar.Value=0;
        try{
            if(path==null){
                Label("KitResult").Text="Downloading the Windows FULL archive from the official LarpCity release…";
                var progress=new Progress<int>(p=>bar.Value=p);
                path=await Providers.Fetch(progress,token.Token);
            }
            token.Token.ThrowIfCancellationRequested();
            Label("KitResult").Text="Checking the archive and support files…";
            Say("Verifying file fingerprints.");
            await Task.Run(()=>Providers.Copy(path,null,Package.Inventory));
            token.Token.ThrowIfCancellationRequested();
            Box("KitPath").Text=path;
            Label("KitResult").Text="11 libraries verified    /    Direct3D 12, DLSS, FSR and Visual C++\\nVIVI supplies its own compiled shader set.".Replace("\\n","\n");
            bar.Value=100;
            valid=true;
            Say("Ready to choose your folders.");
        }catch(Exception e){
            bar.Value=0;
            Label("KitResult").Text="Choose a matching local archive or retry the download.";
            Say(e is OperationCanceledException?"Download cancelled.":e.Message,true);
        }finally{token.Dispose();token=null;Busy(false);}
    }
    async void Next(){
        try{
            if(page==4){win.Close();return;}
            if(page==0){Scan();if(!ok)return;}
            if(page==1&&!valid)return;
            if(page==2){
                if(TitleFile=="" && !Mark("Later"))throw new InvalidOperationException("Choose your title executable or select the option to set it up later.");
                Disk.Destination(Dest,TitleFile,Kit,player);
            }
            if(page==3){
                Disk.Require(PowerShellReady() && ok && valid,"Check the prerequisites again.");
                string dest=Dest, title=TitleFile, source=Kit;bool shortcut=Mark("Shortcut");
                Busy(true);
                Say("Verifying and installing the signed VIVI package…");
                try{
                    string note=await Task.Run(()=>Package.Install(dest,title,source,player,shortcut));
                    Label("Installed").Text=dest+"\n"+note;
                }finally{Busy(false);}
            }
            Show(page+1);
        }catch(Exception e){Say(e.Message,true);}
    }
    [STAThread]
    static int Main(string[] args){
        try{
#if QA
            if(args.Length>0)return Checks.Run(args,new Setup());
#endif
            if(args.Length!=0)return 64;
            var setup=new Setup();setup.win.ShowDialog();return 0;
        }catch(Exception ex){
#if QA
            Console.Error.WriteLine(ex);return 1;
#else
            MessageBox.Show(ex.Message,"VIVI o7 Setup",MessageBoxButton.OK,MessageBoxImage.Error);return 1;
#endif
        }
    }
#if QA
    public void Preview(string dir,string source){
        Box("KitPath").Text=source;
        Label("Gpu").Text=Gpu();
        Label("KitResult").Text="11 libraries verified    /    Direct3D 12, DLSS, FSR and Visual C++\nVIVI supplies its own compiled shader set.";
        Find<CheckBox>("Later").IsChecked=true;
        Label("Installed").Text="VIVI o7 Preview\nAutomatic updates are off by default.";
        Find<ProgressBar>("Bar").Value=100;
        valid=true;
        for(int i=0;i<5;i++){
            Show(i);
            var view=(FrameworkElement)win.Content;
            view.Measure(new Size(866,588));view.Arrange(new Rect(0,0,866,588));view.UpdateLayout();
            var bmp=new RenderTargetBitmap(866,588,96,96,PixelFormats.Pbgra32);
            bmp.Render(view);var enc=new PngBitmapEncoder();enc.Frames.Add(BitmapFrame.Create(bmp));
            using(var f=File.Create(Path.Combine(dir,panels[i]+".png")))enc.Save(f);
        }
    }
#endif
}
