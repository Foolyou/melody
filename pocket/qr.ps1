$ErrorActionPreference='Stop'
. "$PSScriptRoot/settings.ps1"
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Application]::EnableVisualStyles()
$form=[Windows.Forms.Form]::new()
$form.Text='Melody · 手机扫码配对'
$form.StartPosition='CenterScreen'
$form.ClientSize=[Drawing.Size]::new(490,590)
$form.FormBorderStyle='FixedDialog'
$form.MaximizeBox=$false
$form.BackColor=[Drawing.Color]::White
$form.Font=[Drawing.Font]::new('Microsoft YaHei UI',10)
function Add-PairControl($control,$x,$y,$width,$height,$text) {
    $control.SetBounds($x,$y,$width,$height)
    $control.Text=$text
    if ($control -is [Windows.Forms.Label]) { $control.TextAlign='MiddleCenter' }
    $form.Controls.Add($control)
    return $control
}
$title=Add-PairControl ([Windows.Forms.Label]::new()) 0 12 490 35 '用手机相机扫码，在浏览器打开'
$title.Font=[Drawing.Font]::new('Microsoft YaHei UI',14,[Drawing.FontStyle]::Bold)
$site=Add-PairControl ([Windows.Forms.Label]::new()) 0 47 490 28 ([uri]$settings.origin).Authority
$picture=Add-PairControl ([Windows.Forms.PictureBox]::new()) 35 75 420 370 ''
$picture.SizeMode='CenterImage'
$state=Add-PairControl ([Windows.Forms.Label]::new()) 0 444 490 35 ''
$warning=Add-PairControl ([Windows.Forms.Label]::new()) 0 480 490 30 '先扫码的人可查看对话并发消息，请勿分享。'
$warning.Text='在浏览器中登录 Authelia 完成配对，请勿分享二维码。'
$warning.ForeColor=[Drawing.Color]::SaddleBrown
$renew=Add-PairControl ([Windows.Forms.Button]::new()) 45 526 190 43 '刷新二维码'
$manual=Add-PairControl ([Windows.Forms.Button]::new()) 255 526 190 43 '手动配对'
$timer=[Windows.Forms.Timer]::new()
$timer.Interval=500
function Clear-PairImage {
    $timer.Stop()
    if ($picture.Image) { $image=$picture.Image; $picture.Image=$null; $image.Dispose() }
}
function Update-PairClock {
    $left=[math]::Ceiling(120-$script:watch.Elapsed.TotalSeconds)
    if ($left -le 0) {
        Clear-PairImage
        $state.Text='二维码已过期，请点击刷新'
    } else { $state.Text="仅可使用一次  ·  $left 秒后过期" }
}
function New-PairImage {
    Clear-PairImage
    $state.Text='正在生成二维码…'
    $form.Refresh()
    $script:watch=[Diagnostics.Stopwatch]::StartNew()
    try {
        $png=@{origin=($settings.origin+'/pocket');bot=($settings.bot|ConvertFrom-SecureString -AsPlainText);code=($settings.pair|ConvertFrom-SecureString -AsPlainText)} | ConvertTo-Json -Compress | node "$PSScriptRoot/qr.mjs"
        if ($LASTEXITCODE -ne 0) { throw 'Issue' }
        $stream=[IO.MemoryStream]::new([Convert]::FromBase64String($png))
        $source=[Drawing.Image]::FromStream($stream)
        $picture.Image=[Drawing.Bitmap]::new($source)
        $source.Dispose()
        $stream.Dispose()
        Update-PairClock
        $timer.Start()
    } catch { $state.Text='生成失败，请检查网络后刷新或使用手动配对' }
}
$timer.Add_Tick({Update-PairClock})
$renew.Add_Click({New-PairImage})
$manual.Add_Click({$form.DialogResult='Retry'})
$form.Add_Shown({New-PairImage})
$result=$form.ShowDialog()
Clear-PairImage
$timer.Dispose()
$form.Dispose()
if ($result -eq 'Retry') { & "$PSScriptRoot/pair.ps1" }
