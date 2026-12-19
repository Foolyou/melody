$ErrorActionPreference='Stop'
. "$PSScriptRoot/settings.ps1"
$origin=[uri]$settings.origin
Add-Type -AssemblyName System.Windows.Forms
$box = [Windows.Forms.Form]::new()
$box.Text = 'Melody · 仅在自己的设备上配对'
$box.StartPosition = 'CenterScreen'
$box.ClientSize = [Drawing.Size]::new(505,145)
$box.FormBorderStyle = 'FixedDialog'
$box.MaximizeBox = $false
$hint = [Windows.Forms.Label]::new()
$hint.Text = '只向 ' + $origin.Authority + ' 输入。拥有配对码的人可以查看对话和发送消息。'
$hint.SetBounds(16,14,475,42)
$field = [Windows.Forms.TextBox]::new()
$field.SetBounds(16,60,470,28)
$field.ReadOnly = $true
$field.UseSystemPasswordChar = $true
$hint.Text = $origin.Authority + '/pocket/ · 登录 Authelia 后输入配对码'
$field.Text = $settings.pair | ConvertFrom-SecureString -AsPlainText
$show = [Windows.Forms.CheckBox]::new()
$show.Text = '显示配对码'
$show.SetBounds(16,100,135,30)
$show.Add_CheckedChanged({$field.UseSystemPasswordChar = !$show.Checked})
$copy = [Windows.Forms.Button]::new()
$copy.Text = '复制到剪贴板'
$copy.SetBounds(345,100,140,30)
$copy.Add_Click({[Windows.Forms.Clipboard]::SetText($field.Text);$copy.Text='已复制'})
$box.Controls.AddRange(@($hint,$field,$show,$copy))
[void]$box.ShowDialog()
$box.Dispose()
