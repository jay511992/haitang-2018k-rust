$projectDir = (Get-Location).Path
$inPath     = Join-Path $projectDir "bin\Release\net8.0"
$outPath    = Join-Path $inPath "Obfuscated"
$configPath = Join-Path $inPath "obfuscar.generated.xml"
$targetPath = Join-Path $inPath "HaiTang.Library.2018k.dll"

if (!(Test-Path $inPath)) { Write-Host "[Obfuscar] ERROR: Input dir not found $inPath"; exit 1 }
if (!(Test-Path $targetPath)) { Write-Host "[Obfuscar] ERROR: Target DLL not found $targetPath"; exit 1 }
if (!(Test-Path $outPath)) { New-Item -ItemType Directory -Path $outPath -Force | Out-Null }

$content = @"
<?xml version='1.0'?>
<Obfuscator>
	<Var name="InPath" value="$inPath" />
	<Var name="OutPath" value="$outPath" />
	<Var name="KeepPublicApi" value="true" />
	<Var name="HidePrivateApi" value="false" />
	<Var name="UseUnicodeNames" value="true" />
	<Var name="HideStrings" value="true" />
	<Var name="ReuseNames" value="true" />
	<Module file="$targetPath" />
</Obfuscator>
"@

[System.IO.File]::WriteAllText($configPath, $content, [System.Text.Encoding]::UTF8)
Write-Host "[Obfuscar] config generated"
exit 0
