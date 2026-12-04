# Auto-hide app bars served by OmarchyShell: one bar per edge per monitor. Run with the shell host as the shell.
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $MyInvocation.MyCommand.Path
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;using System.Runtime.InteropServices;
public static class AppBarProbe {
 [StructLayout(LayoutKind.Sequential)]public struct Rect{public int left,top,right,bottom;}
 [StructLayout(LayoutKind.Sequential)]public struct AppBarData{public uint cbSize;public IntPtr hWnd;public uint uCallbackMessage,uEdge;public Rect rc;public IntPtr lParam;}
 [DllImport("shell32.dll")]static extern UIntPtr SHAppBarMessage(uint message,ref AppBarData data);
 public static long Send(uint message,IntPtr window,uint edge,bool flag){
  var d=new AppBarData();d.cbSize=(uint)Marshal.SizeOf(typeof(AppBarData));d.hWnd=window;d.uEdge=edge;d.lParam=(IntPtr)(flag?1:0);
  return (long)(ulong)SHAppBarMessage(message,ref d);}
}
'@
$rows=[Collections.Generic.List[object]]::new()
function Check($name,[bool]$ok,$detail=''){$rows.Add(@{name=$name;passed=$ok;detail=$detail});if(-not $ok){throw "$name ($detail)"}}
$NEW=0;$REMOVE=1;$GETAUTO=7;$SETAUTO=8;$BOTTOM=3
$a=[Windows.Forms.Form]::new();$b=[Windows.Forms.Form]::new()
foreach($f in $a,$b){$f.ShowInTaskbar=$false;$f.Opacity=0;$f.Show()}
$log=Join-Path $env:LOCALAPPDATA 'OmarchyShell\shell.log'
# Lines before this count belong to earlier runs.
$before=if(Test-Path $log){@(Get-Content $log).Count}else{0}
try{
 foreach($f in $a,$b){[void][AppBarProbe]::Send($NEW,$f.Handle,$BOTTOM,$false)}
 Check 'First bar claims the bottom edge' ([AppBarProbe]::Send($SETAUTO,$a.Handle,$BOTTOM,$true) -eq 1)
 Check 'Second bar is refused the same edge' ([AppBarProbe]::Send($SETAUTO,$b.Handle,$BOTTOM,$true) -eq 0)
 Check 'GETAUTOHIDEBAR returns the first bar' ([AppBarProbe]::Send($GETAUTO,[IntPtr]::Zero,$BOTTOM,$false) -eq $a.Handle.ToInt64())
 [void][AppBarProbe]::Send($REMOVE,$a.Handle,$BOTTOM,$false)
 Check 'After the first bar is removed the second may claim the edge' ([AppBarProbe]::Send($SETAUTO,$b.Handle,$BOTTOM,$true) -eq 1)
 $new=@(Get-Content $log|Select-Object -Skip $before)
 Check 'shell.log records the claims' (($new -match 'auto-hide Bottom claim ok') -and ($new -match 'auto-hide Bottom claim refused'))
}catch{$rows.Add(@{name='Shell app-bar harness';passed=$false;detail=$_.Exception.ToString()})}
finally{
 foreach($f in $a,$b){[void][AppBarProbe]::Send($REMOVE,$f.Handle,$BOTTOM,$false);$f.Close()}
 $rows|ConvertTo-Json -Depth 6|Set-Content -Encoding UTF8 (Join-Path $root 'shell-appbar-result.json')
 if($rows|Where-Object{-not $_.passed}){exit 1}
}
