$configPath=Join-Path $HOME '.melody-pocket/relay.xml'
if (!(Test-Path -LiteralPath $configPath)) { throw 'Configure the Authelia relay first.' }
$settings = Import-Clixml -LiteralPath $configPath
if ($settings.origin -cnotmatch '^https://[a-z0-9.-]+(:[0-9]{1,5})?$') { throw 'Invalid remote origin.' }
