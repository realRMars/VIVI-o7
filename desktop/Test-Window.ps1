#requires -Version 7.2
param([string]$Folder)
$ErrorActionPreference='Stop'
$qaRoot=Split-Path $PSScriptRoot
$qaDir=Join-Path $qaRoot ('window-check-'+[guid]::NewGuid().ToString('N'))
$null=[IO.Directory]::CreateDirectory($qaDir)
. "$Folder\VIVI.ps1" -Preview $qaDir
$script:count=0
function Test-WindowRule([bool]$condition,[string]$goal){
    if(!$condition){throw "Window check failed $goal"}
    $script:count++
}
function Press-WindowControl([string]$control){
    (View $control).RaiseEvent([Windows.RoutedEventArgs]::new([Windows.Controls.Button]::ClickEvent))
}
$surfaceGrid=$window.Content
$script:options=Read-ViviStarter
Redraw-Vivi
if($private){Status 'Ready for launch checks'}
Test-WindowRule (!$script:go -and !$window.IsVisible) 'offscreen only'
Test-WindowRule ($window.ResizeMode -eq 'CanResize' -and $script:frameChrome.ResizeBorderThickness.Left -gt 0) 'native resize edges'
Test-WindowRule ([Windows.Shell.WindowChrome]::GetWindowChrome($window) -eq $script:frameChrome) 'native window chrome'
Test-WindowRule ((View Play).Content -notmatch '\d' -and (View RunBanner).Text -notmatch '\d' -and (View LastRun).Text -notmatch '537|538') 'session number hidden'
Test-WindowRule ([Windows.Shell.WindowChrome]::GetIsHitTestVisibleInChrome((View Maximize))) 'maximize button clickable'
Test-WindowRule ([Windows.Shell.WindowChrome]::GetIsHitTestVisibleInChrome((View FullScreen))) 'fullscreen button clickable'
foreach($size in @(@(740,480),@(1090,735),@(1366,768),@(1920,1080),@(1060,1080),@(2560,1080))){
    $w=$size[0];$h=$size[1]
    $res=[Windows.Size]::new($w,$h)
    foreach($tab in $pages){
        Show-ViviPage $tab
        $surfaceGrid.Measure($res)
        $surfaceGrid.Arrange([Windows.Rect]::new($res))
        $surfaceGrid.UpdateLayout()
        $surfaceGrid.Measure($res)
        $surfaceGrid.Arrange([Windows.Rect]::new($res))
        $surfaceGrid.UpdateLayout()
        $panel=View AppSurface
        $loc=$panel.TranslatePoint([Windows.Point]::new(0,0),$surfaceGrid)
        $end=$panel.TranslatePoint([Windows.Point]::new($panel.ActualWidth,$panel.ActualHeight),$surfaceGrid)
        Test-WindowRule ([math]::Abs($loc.X) -lt 2 -and [math]::Abs($loc.Y) -lt 2 -and [math]::Abs($end.X-$w) -lt 2 -and [math]::Abs($end.Y-$h) -lt 2) "edges $w $h $tab $loc $end"
        foreach($id in 'FullScreen','Maximize','Quit','Play','NavSupport'){
            $button=View $id
            $begin=$button.TranslatePoint([Windows.Point]::new(0,0),$surfaceGrid)
            $end=$button.TranslatePoint([Windows.Point]::new($button.ActualWidth,$button.ActualHeight),$surfaceGrid)
            Test-WindowRule ($begin.X -ge 0 -and $begin.Y -ge 0 -and $end.X -le $w+1 -and $end.Y -le $h+1 -and $end.X -gt $begin.X) "visible $id $w $tab"
        }
        if(($w -eq 1366 -and $tab -in 'Home','Setup','Hud') -or ($w -eq 740 -and $tab -eq 'Home')){
            $shot=[Windows.Media.Imaging.RenderTargetBitmap]::new($w,$h,96,96,[Windows.Media.PixelFormats]::Pbgra32)
            $shot.Render($surfaceGrid)
            $encoder=[Windows.Media.Imaging.PngBitmapEncoder]::new()
            $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($shot))
            $file=[IO.File]::Open("$qaDir\$tab-$w.png",'CreateNew','Write')
            try{$encoder.Save($file)}finally{$file.Dispose()}
        }
    }
}
$window.Width=950
$window.Height=620
Press-WindowControl 'Maximize'
Test-WindowRule ($window.WindowState -eq 'Maximized' -and !$script:fullView) 'maximize button'
Press-WindowControl 'FullScreen'
Test-WindowRule ($script:fullView -and $window.WindowStyle -eq 'None' -and $window.WindowState -eq 'Maximized') 'fullscreen from maximized'
Test-WindowRule (Use-ViviWindowKey 'Escape' $false) 'escape key handled'
Test-WindowRule (!$script:fullView -and $window.WindowState -eq 'Maximized' -and $window.ResizeMode -eq 'CanResize') 'return to maximized'
Press-WindowControl 'Maximize'
Test-WindowRule ($window.WindowState -eq 'Normal') 'restore'
Test-WindowRule (Use-ViviWindowKey 'F11' $false) 'F11 handled'
Test-WindowRule ($script:fullView -and $window.WindowState -eq 'Maximized') 'F11 enters fullscreen'
$null=Use-ViviWindowKey 'F11' $true
Test-WindowRule $script:fullView 'autorepeat suppressed'
$null=Use-ViviWindowKey 'F11' $false
Test-WindowRule (!$script:fullView -and $window.WindowState -eq 'Normal' -and $window.Width -eq 950 -and $window.Height -eq 620) 'restore original dimensions'
Test-WindowRule (!(Use-ViviWindowKey 'Escape' $false) -and !(Use-ViviWindowKey 'F10' $false)) 'normal keys left alone'
Test-WindowRule (!$script:go -and !$window.IsVisible) 'no launch'
"Passed $script:count window assertions across $($pages.Count) pages and six frame sizes. $qaDir"
