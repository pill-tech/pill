# Installs pill on Windows: https://pill.dev/install.ps1, generated from pill/scripts/install.ps1 in git.
#
#   powershell -ExecutionPolicy Bypass -c "irm https://pill.dev/install.ps1 | iex"
#
# The same checks as install.sh, in the same order: before any downloaded byte
# runs, the release manifest's signature is checked against the release keys
# below (ssh-keygen -Y verify, from the Windows OpenSSH client, or .NET for
# one made in a browser), then its channel, expiry, sequence and version,
# then the tarball's size and SHA-256.
#
#   PILL_VERSION=1.2.3       a release, not the newest
#   PILL_SHA256=<hex>        the tarball's SHA-256, checked as well
#   PILL_INSTALL_DIR=<dir>   default %LOCALAPPDATA%\pill\bin
#   PILL_HOME=<dir>          default %LOCALAPPDATA%\pill
#   PILL_BASE_URL=<url>      a mirror, https:// or file:// (default https://releases.pill.dev)
#   -AllowDowngrade          or PILL_ALLOW_DOWNGRADE=1: install an older release
param([switch]$AllowDowngrade)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3.0

$asFile = [bool]$PSCommandPath
function Fail([string]$msg) {
  [Console]::Error.WriteLine("pill install: $msg")
  if ($asFile) { exit 1 } else { throw "pill install: $msg" }
}

$onWindows = [Environment]::OSVersion.Platform -eq 'Win32NT'
$exe = if ($onWindows) { '.exe' } else { '' }
$allow = $AllowDowngrade.IsPresent -or ($env:PILL_ALLOW_DOWNGRADE -eq '1')
$base = if ($env:PILL_BASE_URL) { $env:PILL_BASE_URL.TrimEnd('/') } else { 'https://releases.pill.dev' }
if ($onWindows) {
  $installDir = if ($env:PILL_INSTALL_DIR) { $env:PILL_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'pill\bin' }
  $pillHome = if ($env:PILL_HOME) { $env:PILL_HOME } else { Join-Path $env:LOCALAPPDATA 'pill' }
} else {
  $installDir = if ($env:PILL_INSTALL_DIR) { $env:PILL_INSTALL_DIR } else { Join-Path $HOME '.local/bin' }
  $data = if ($env:XDG_DATA_HOME) { $env:XDG_DATA_HOME } else { Join-Path $HOME '.local/share' }
  $pillHome = if ($env:PILL_HOME) { $env:PILL_HOME } else { Join-Path $data 'pill' }
}
$github = 'https://github.com/pill-tech/pill/releases/download'
if (-not ($base -like 'https://*' -or $base -like 'file://*')) { Fail 'PILL_BASE_URL must be https:// or file://' }
$curl = if ($onWindows) { 'curl.exe' } else { 'curl' }
$versionPattern = '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'

function Fetch([string]$url, [string]$out) {
  if ($url -like 'https://*') { & $curl --proto '=https' --tlsv1.2 -fsSL --retry 2 -o $out $url 2>$null }
  elseif ($url -like 'file://*' -and $base -like 'file://*') { & $curl --proto '=file' -fsSL -o $out $url 2>$null }
  else { return $false }
  return ($LASTEXITCODE -eq 0)
}

function Sha256([string]$path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() }

# One argument as a Windows command line holds it, which the program reads
# back as it was (CommandLineToArgvW's rules): in quotes, each quote in it and
# the backslashes right before one (or before the closing quote) escaped.
function Quote-Argument([string]$argument) {
  '"' + (($argument -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
}

# Runs a program with a file's exact bytes on its standard input; what it
# printed (stdout, then stderr) is left in $script:lastOutput. Each argument
# reaches it as it is: in a list where .NET has one, else (Windows PowerShell
# 5.1) quoted.
function Invoke-WithInput([string]$program, [string[]]$arguments, [string]$inputFile) {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $program
  if ($psi.PSObject.Properties['ArgumentList']) { foreach ($argument in $arguments) { $psi.ArgumentList.Add($argument) } }
  else { $psi.Arguments = ($arguments | ForEach-Object { Quote-Argument $_ }) -join ' ' }
  $psi.UseShellExecute = $false
  $psi.RedirectStandardInput = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $p = [System.Diagnostics.Process]::Start($psi)
  $errTask = $p.StandardError.ReadToEndAsync()
  $outTask = $p.StandardOutput.ReadToEndAsync()
  $bytes = [IO.File]::ReadAllBytes($inputFile)
  $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
  $p.StandardInput.Close()
  $p.WaitForExit()
  $script:lastOutput = $outTask.Result + $errTask.Result
  return $p.ExitCode
}

# Whether an entry of the tarball, as `tar -tv` says it, is a file, a folder
# or a link that stays under $top once unpacked.
function Test-SafeEntry([string]$entry, [string]$top) {
  if ($entry -cmatch '^[-d]') { return $true }
  $arrow = if ($entry -cmatch '^l') { ' -> ' } elseif ($entry -cmatch '^h') { ' link to ' } else { return $false }
  $parts = $entry -csplit [regex]::Escape($arrow)
  if ($parts.Count -ne 2 -or -not $parts[1] -or $parts[1].Contains('..')) { return $false }
  if ($arrow -ceq ' link to ') { return $parts[1].StartsWith("$top/") }
  return $parts[1] -notmatch '^/|\\|^[A-Za-z]:'
}

# Did the YubiKey that made the release signature have its PIN given? As
# install.sh's pin_given: ssh-keygen -Y verify takes a YubiKey signature
# whatever its FIDO flags say, so they are read from what ssh-keygen -vv says
# of the signature it has just verified, and must say it was touched (0x01)
# and its PIN given (0x04). A plain Ed25519 key's has no flags. OpenSSH
# prints them from 8.2 on (checked below); output without them fails closed.
function Test-PinGiven([string]$said) {
  $lines = $said -split "`r?`n"
  if ($lines -match '^Good "pill-release" signature for pill-release with ED25519 key SHA256:') { return $true }
  if (-not ($lines -match '^Good "pill-release" signature for pill-release with ED25519-SK key SHA256:')) { return $false }
  $flags = @($lines | Where-Object { $_ -match '^debug[0-9]: [A-Za-z_]*: signature details: counter = [0-9]*, flags = 0x([0-9a-f]{2})$' } | ForEach-Object { [Convert]::ToInt32(($_ -replace '^.*flags = 0x', ''), 16) })
  return ($flags.Count -eq 1 -and ($flags[0] -band 5) -eq 5)
}

# The ssh-keygen that checks a release signature, refused when too old to.
function Get-Keygen {
  $keygen = Get-Command ssh-keygen -ErrorAction SilentlyContinue
  if (-not $keygen) { Fail 'ssh-keygen (the OpenSSH client, 8.2 or later) is needed to check the release signature' }
  $sshV = try { (& ssh -V 2>&1 | Out-String) } catch { '' }
  if ($sshV -match 'OpenSSH_(?:for_Windows_)?([0-9]+)\.([0-9]+)') {
    $maj = [int]$Matches[1]; $min = [int]$Matches[2]
    if ($maj -lt 8 -or ($maj -eq 8 -and $min -lt 2)) { Fail "OpenSSH $maj.$min is too old to check the release signature; 8.2 or later is needed" }
  }
  return $keygen.Source
}

# A signature may also be a YubiKey's made in a browser (WebAuthn, ES256):
# Test-WebAuthn checks one as install.sh's webauthn_ok does. It is held to
# what Windows PowerShell 5.1's .NET Framework has: no
# ImportSubjectPublicKeyInfo, no DSASignatureFormat. So the key's point and
# the signature's two numbers are read from their DER here, their one
# encoding alone. Text is compared by its code units (Test-Same): -ceq
# compares as a language does and passes over characters it finds
# weightless. Anything unreadable throws, and is then refused.
function Test-Same([string]$a, [string]$b) { return [string]::Equals($a, $b, [StringComparison]::Ordinal) }

# The bytes of base64url with no padding, its one way of writing them alone.
function Read-WaBytes([string]$text) {
  $abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_'
  if ($text.Length -eq 0 -or $text.Length % 4 -eq 1) { throw 'not base64url' }
  $out = New-Object 'System.Collections.Generic.List[byte]'
  $v = 0; $bits = 0
  foreach ($c in $text.ToCharArray()) {
    $k = $abc.IndexOf([char]$c)
    if ($k -lt 0) { throw 'not base64url' }
    $v = ($v -shl 6) -bor $k; $bits += 6
    if ($bits -ge 8) { $bits -= 8; $out.Add([byte]($v -shr $bits)); $v = $v -band ((1 -shl $bits) - 1) }
  }
  if ($v -ne 0) { throw 'not base64url' }
  return , $out.ToArray()
}

# A JSON reader over $j.b, the text's bytes, from $j.p. A byte past the end
# reads as -1. Strings are answered with whatever is not plain ASCII written
# \N;, so an escaped name is the name it stands for.
function Get-WaByte($j) { if ($j.p -lt $j.b.Length) { return [int]$j.b[$j.p] } else { return -1 } }
function Step-Wa($j) { $c = Get-WaByte $j; $j.p++; return $c }
function Skip-WaSpace($j) { while (@(32, 9, 10, 13) -contains (Get-WaByte $j)) { $j.p++ } }

function Read-WaHex4($j) {
  $v = 0
  for ($i = 0; $i -lt 4; $i++) {
    $c = Step-Wa $j
    if ($c -ge 48 -and $c -le 57) { $c -= 48 }
    elseif ($c -ge 65 -and $c -le 70) { $c -= 55 }
    elseif ($c -ge 97 -and $c -le 102) { $c -= 87 }
    else { throw 'not JSON' }
    $v = $v * 16 + $c
  }
  return $v
}

function Read-WaString($j) {
  if ((Step-Wa $j) -ne 34) { throw 'not JSON' }
  $s = New-Object System.Text.StringBuilder
  while ($true) {
    $c = Step-Wa $j
    if ($c -eq 34) { return $s.ToString() }
    if ($c -lt 32) { throw 'not JSON' }
    $v = $c
    if ($c -eq 92) {
      $c = Step-Wa $j
      switch ($c) {
        34 { $v = 34 } 92 { $v = 92 } 47 { $v = 47 }
        98 { $v = 8 } 102 { $v = 12 } 110 { $v = 10 } 114 { $v = 13 } 116 { $v = 9 }
        117 {
          $v = Read-WaHex4 $j
          if ($v -ge 0xDC00 -and $v -le 0xDFFF) { throw 'not JSON' }
          if ($v -ge 0xD800 -and $v -le 0xDBFF) {
            if ((Step-Wa $j) -ne 92 -or (Step-Wa $j) -ne 117) { throw 'not JSON' }
            $low = Read-WaHex4 $j
            if ($low -lt 0xDC00 -or $low -gt 0xDFFF) { throw 'not JSON' }
          }
        }
        default { throw 'not JSON' }
      }
    }
    if ($v -ge 32 -and $v -le 126 -and $v -ne 92) { [void]$s.Append([char]$v) } else { [void]$s.Append('\' + $v + ';') }
  }
}

function Read-WaDigits($j) {
  $from = $j.p
  while ((Get-WaByte $j) -ge 48 -and (Get-WaByte $j) -le 57) { $j.p++ }
  if ($j.p -eq $from) { throw 'not JSON' }
}

# Any value, as its kind and, for a string, its text.
function Read-WaValue($j, [int]$depth) {
  if ($depth -gt 64) { throw 'not JSON' }
  Skip-WaSpace $j
  $c = Get-WaByte $j
  if ($c -eq 34) { return @{ kind = 'string'; text = (Read-WaString $j) } }
  if ($c -eq 123 -or $c -eq 91) {
    $close = if ($c -eq 123) { 125 } else { 93 }
    $j.p++
    Skip-WaSpace $j
    if ((Get-WaByte $j) -eq $close) { $j.p++; return @{ kind = 'nest'; text = '' } }
    while ($true) {
      if ($close -eq 125) {
        Skip-WaSpace $j
        [void](Read-WaString $j)
        Skip-WaSpace $j
        if ((Step-Wa $j) -ne 58) { throw 'not JSON' }
      }
      [void](Read-WaValue $j ($depth + 1))
      Skip-WaSpace $j
      $c = Step-Wa $j
      if ($c -eq 44) { continue }
      if ($c -ne $close) { throw 'not JSON' }
      return @{ kind = 'nest'; text = '' }
    }
  }
  $word = switch ($c) { 116 { 'true' } 102 { 'false' } 110 { 'null' } default { '' } }
  if ($word) {
    foreach ($w in $word.ToCharArray()) { if ((Step-Wa $j) -ne [int]$w) { throw 'not JSON' } }
    return @{ kind = $word; text = '' }
  }
  if ($c -eq 45) { $j.p++ }
  if ((Get-WaByte $j) -eq 48) { $j.p++ } else { Read-WaDigits $j }
  if ((Get-WaByte $j) -eq 46) { $j.p++; Read-WaDigits $j }
  if (@(101, 69) -contains (Get-WaByte $j)) {
    $j.p++
    if (@(43, 45) -contains (Get-WaByte $j)) { $j.p++ }
    Read-WaDigits $j
  }
  return @{ kind = 'number'; text = '' }
}

# Is $client (clientDataJSON) one JSON object that says "type" webauthn.get,
# "challenge" and "origin" as given, each once, and "crossOrigin" false if
# at all?
function Test-WaClient([byte[]]$client, [string]$challenge, [string]$origin) {
  if ($client.Length -gt 4096) { return $false }
  [void](New-Object System.Text.UTF8Encoding($false, $true)).GetString($client)
  $want = New-Object 'System.Collections.Generic.Dictionary[string,string]'
  $want.Add('type', 'webauthn.get'); $want.Add('challenge', $challenge); $want.Add('origin', $origin); $want.Add('crossOrigin', '')
  $said = New-Object 'System.Collections.Generic.HashSet[string]'
  $j = @{ b = $client; p = 0 }
  Skip-WaSpace $j
  if ((Step-Wa $j) -ne 123) { return $false }
  while ($true) {
    Skip-WaSpace $j
    $name = Read-WaString $j
    Skip-WaSpace $j
    if ((Step-Wa $j) -ne 58) { return $false }
    $value = Read-WaValue $j 1
    if ($want.ContainsKey($name)) {
      if (-not $said.Add($name)) { return $false }
      if (Test-Same $name 'crossOrigin') { if (-not (Test-Same $value.kind 'false')) { return $false } }
      elseif (-not (Test-Same $value.kind 'string') -or -not (Test-Same $value.text $want[$name])) { return $false }
    }
    Skip-WaSpace $j
    $c = Step-Wa $j
    if ($c -eq 44) { continue }
    if ($c -ne 125) { return $false }
    break
  }
  Skip-WaSpace $j
  return ($j.p -eq $client.Length -and $said.Contains('type') -and $said.Contains('challenge') -and $said.Contains('origin'))
}

# A DER ECDSA signature's two numbers, 32 bytes each, one after the other.
function Read-WaDer([byte[]]$der) {
  if ($der.Length -lt 8 -or $der.Length -gt 72 -or $der[0] -ne 0x30 -or $der[1] -ne $der.Length - 2) { throw 'not DER' }
  $out = New-Object byte[] 64
  $p = 2
  foreach ($end in 32, 64) {
    if ($der[$p] -ne 0x02) { throw 'not DER' }
    $n = [int]$der[$p + 1]; $p += 2
    if ($n -lt 1 -or $n -gt 33 -or $p + $n -gt $der.Length) { throw 'not DER' }
    if ($der[$p] -ge 0x80) { throw 'not DER' }
    if ($der[$p] -eq 0) {
      # A zero in front only where the next byte would read as a sign.
      if ($n -eq 1 -or $der[$p + 1] -lt 0x80) { throw 'not DER' }
      $p++; $n--
    }
    if ($n -gt 32) { throw 'not DER' }
    [Array]::Copy($der, $p, $out, $end - $n, $n)
    $p += $n
  }
  if ($p -ne $der.Length) { throw 'not DER' }
  return , $out
}

function Get-WaSha256([byte[]]$bytes) {
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try { return , $sha.ComputeHash($bytes) } finally { $sha.Dispose() }
}

# Is $sigFile a WebAuthn signature over $file, by one of $keys (`<id> <rp_id>
# <PIN required: 1 or 0> <key>` a line)? 'ok' when it is; 'no-pin' when the
# YubiKey was not touched or its PIN not given; 'bad' for anything else.
function Test-WebAuthn([string]$file, [string]$sigFile, [string]$keys) {
  try {
    $raw = [IO.File]::ReadAllBytes($sigFile)
    if ($raw.Length -gt 17408) { return 'bad' }
    # A byte a character, so that nothing in the file is lost to decoding.
    $text = [Text.Encoding]::GetEncoding(28591).GetString($raw)
    $l = $text.Split([char]10)
    if ($l.Length -ne 11) { return 'bad' }
    $v = @{}
    foreach ($at in @(4, 'rp='), @(5, 'pub='), @(6, 'auth='), @(7, 'client='), @(8, 'sig=')) {
      if (-not $l[$at[0]].StartsWith($at[1], [StringComparison]::Ordinal)) { return 'bad' }
      $v[$at[1]] = $l[$at[0]].Substring($at[1].Length)
    }
    $rp = $v['rp=']; $pub = $v['pub=']
    # Written out again it must be the same file: no other line, order,
    # namespace or ending in it.
    $again = (@('-----BEGIN PILL WEBAUTHN SIGNATURE-----', 'v=1', 'alg=ES256', 'ns=pill-release', "rp=$rp", "pub=$pub", ('auth=' + $v['auth=']), ('client=' + $v['client=']), ('sig=' + $v['sig=']), '-----END PILL WEBAUTHN SIGNATURE-----') -join "`n") + "`n"
    if (-not (Test-Same $again $text)) { return 'bad' }

    # The key it names is one of ours.
    $uv = ''
    foreach ($line in $keys.Replace("`r", '').Split([char]10)) {
      $w = $line.Split([char]32)
      if ($line.StartsWith('#') -or $w.Length -ne 4) { continue }
      if ((Test-Same $w[1] $rp) -and (Test-Same $w[3] $pub)) { $uv = $w[2]; break }
    }
    if (-not (Test-Same $uv '0') -and -not (Test-Same $uv '1')) { return 'bad' }

    $auth = Read-WaBytes $v['auth=']
    $client = Read-WaBytes $v['client=']
    $rs = Read-WaDer (Read-WaBytes $v['sig='])

    # What the YubiKey says: the site it signed for, and its flags.
    if ($auth.Length -lt 37 -or $auth.Length -gt 4096) { return 'bad' }
    $ascii = [Text.Encoding]::ASCII
    if (-not (Test-Same ([BitConverter]::ToString($auth, 0, 32)) ([BitConverter]::ToString((Get-WaSha256 $ascii.GetBytes($rp)))))) { return 'bad' }

    # What the browser says: made on that site, for this very file.
    $over = [byte[]]($ascii.GetBytes("pill-webauthn-v1`0pill-release`0") + (Get-WaSha256 ([IO.File]::ReadAllBytes($file))))
    $challenge = [Convert]::ToBase64String((Get-WaSha256 $over)).TrimEnd('=').Replace('+', '-').Replace('/', '_')
    if (-not (Test-WaClient $client $challenge "https://$rp")) { return 'bad' }

    # The signature over both, by the key: an uncompressed P-256 point after
    # the 27 bytes that say so.
    $spki = Read-WaBytes ($pub.TrimEnd('=').Replace('+', '-').Replace('/', '_'))
    if ($spki.Length -ne 91 -or -not (Test-Same ([BitConverter]::ToString($spki, 0, 27)) '30-59-30-13-06-07-2A-86-48-CE-3D-02-01-06-08-2A-86-48-CE-3D-03-01-07-03-42-00-04')) { return 'bad' }
    $q = New-Object System.Security.Cryptography.ECPoint
    $q.X = [byte[]]$spki[27..58]
    $q.Y = [byte[]]$spki[59..90]
    $params = New-Object System.Security.Cryptography.ECParameters
    $params.Curve = [System.Security.Cryptography.ECCurve+NamedCurves]::nistP256
    $params.Q = $q
    $signed = [byte[]]($auth + (Get-WaSha256 $client))
    $ec = [System.Security.Cryptography.ECDsa]::Create($params)
    try { $good = $ec.VerifyData($signed, $rs, [System.Security.Cryptography.HashAlgorithmName]::SHA256) } finally { $ec.Dispose() }
    if ($good -isnot [bool] -or -not $good) { return 'bad' }

    # Now that they are known to be the YubiKey's own words, the flags: it
    # was touched (0x01), and where the key asks for it its PIN given (0x04).
    if (($auth[32] -band 1) -ne 1) { return 'no-pin' }
    if ((Test-Same $uv '1') -and ($auth[32] -band 4) -ne 4) { return 'no-pin' }
    return 'ok'
  } catch {
    return 'bad'
  }
}

# Is $a older than $b? MAJOR.MINOR.PATCH[-pre], ordered as semver orders them.
function Test-Older([string]$a, [string]$b) {
  $a = ($a -split '\+')[0]; $b = ($b -split '\+')[0]
  $ac, $ap = $a -split '-', 2; $bc, $bp = $b -split '-', 2
  $x = $ac -split '\.'; $y = $bc -split '\.'
  for ($i = 0; $i -lt 3; $i++) {
    if ([bigint]$x[$i] -lt [bigint]$y[$i]) { return $true }
    if ([bigint]$x[$i] -gt [bigint]$y[$i]) { return $false }
  }
  if (-not $ap) { return $false }
  if (-not $bp) { return $true }
  $x = $ap -split '\.'; $y = $bp -split '\.'
  for ($i = 0; $i -lt $x.Count -and $i -lt $y.Count; $i++) {
    if ($x[$i] -ceq $y[$i]) { continue }
    $xn = $x[$i] -match '^[0-9]+$'; $yn = $y[$i] -match '^[0-9]+$'
    if ($xn -and $yn) { return ([bigint]$x[$i] -lt [bigint]$y[$i]) }
    if ($xn) { return $true }
    if ($yn) { return $false }
    return ([string]::CompareOrdinal($x[$i], $y[$i]) -lt 0)
  }
  return ($x.Count -lt $y.Count)
}

if (-not (Get-Command $curl -ErrorAction SilentlyContinue)) { Fail 'curl is needed' }

$tmp = Join-Path ([IO.Path]::GetTempPath()) ('pill-install-' + [guid]::NewGuid().ToString('n'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
  $signers = Join-Path $tmp 'allowed_signers'
  [IO.File]::WriteAllText($signers, @'
# BEGIN PILL RELEASE KEYS
pill-release namespaces="pill-release" sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIA/+AVc5HgGCHbEVeMJMPMsvSHaN5eXCtIxKR0ENsOgEAAAAEHNzaDpwaWxsLXJlbGVhc2U=
pill-release namespaces="pill-release" sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIOyWJ9Uz2syL8uvpa9tbe+oIfc/k0fwHFmGIQ8Ytd/mdAAAAEHNzaDpwaWxsLXJlbGVhc2U=
# END PILL RELEASE KEYS
'@.Replace("`r`n", "`n"))
  # <id> <rp_id> <PIN required: 1 or 0> <key>: `pill-release webauthn-keys`.
  $webauthnKeys = @'
# BEGIN PILL WEBAUTHN KEYS
yubikey-web-primary release-sign.pill.dev 1 MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEr1gJz48a01mX4JzKNo36MR2nHX1Btc773q72vVGuimd8z9KIKBKcgB7iinVlL7SgUytt57Ttnpb3ZGr5SdOowQ==
yubikey-web-backup release-sign.pill.dev 1 MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEo1uz2Wnt/0aRrd499yJ2o5X1p3Q5pc7vx71VQPXALh+0DoWuwCZaVZKZRBSCxMAQm8Ds1VzmZQOmhNUtIE2Duw==
# END PILL WEBAUTHN KEYS
'@

  # 1. The manifest and its signature, checked before a field is read.
  $want = ''
  if ($env:PILL_VERSION) {
    $want = $env:PILL_VERSION.TrimStart('v')
    if ($want -notmatch $versionPattern) { Fail "PILL_VERSION $($env:PILL_VERSION) is not a version" }
    $where = "$base/v$want/manifest.json"
  } else {
    $where = "$base/channels/stable.json"
  }
  $m = Join-Path $tmp 'manifest.json'
  if (-not (Fetch $where $m)) { Fail "could not download $where" }
  if (-not (Fetch "$where.sig" "$m.sig")) { Fail "could not download $where.sig" }
  $unsigned = 'the release signature does not verify: refusing to install'
  $noPin = 'the release signature does not say the YubiKey was touched and its PIN given: refusing to install'
  # Read whole below: no signature of either kind is near this long.
  if ((Get-Item -LiteralPath "$m.sig").Length -gt 17408) { Fail $unsigned }
  $first = ([IO.File]::ReadAllText("$m.sig") -split "`r?`n")[0]
  if (Test-Same $first '-----BEGIN SSH SIGNATURE-----') {
    $code = Invoke-WithInput (Get-Keygen) @('-vv', '-Y', 'verify', '-f', $signers, '-I', 'pill-release', '-n', 'pill-release', '-s', "$m.sig") $m
    if ($code -ne 0) { Fail $unsigned }
    if (-not (Test-PinGiven $script:lastOutput)) { Fail $noPin }
  } elseif (Test-Same $first '-----BEGIN PILL WEBAUTHN SIGNATURE-----') {
    $signed = Test-WebAuthn $m "$m.sig" $webauthnKeys
    if (Test-Same $signed 'no-pin') { Fail $noPin }
    if (-not (Test-Same $signed 'ok')) { Fail $unsigned }
  } else { Fail $unsigned }

  # 2. Its fields, in the manifest's fixed one-field-a-line layout.
  $lines = [IO.File]::ReadAllText($m) -split "`n"
  function Field([string]$name) {
    foreach ($l in $lines) { if ($l -match ('^  "' + $name + '": (.*),$')) { return $Matches[1].Trim('"') } }
    return ''
  }
  $channel = Field 'channel'; $version = Field 'version'; $seq = Field 'manifest_seq'; $expires = Field 'expires_at'
  if ($channel -ne 'stable') { Fail "the manifest is for the '$channel' channel, not stable" }
  if ($version -notmatch $versionPattern) { Fail "the manifest's version is unreadable" }
  if ($seq -notmatch '^[0-9]+$' -or $expires -notmatch '^[0-9]+$') { Fail 'the manifest is unreadable' }
  if ($want -and $version -ne $want) { Fail "asked for $want, the manifest is for $version" }
  if ([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() -ge [int64]$expires) { Fail "the manifest expired at ${expires}: the mirror is stale" }
  $msha = Sha256 $m
  $seqFile = Join-Path $pillHome 'manifest_seq'
  if (Test-Path -LiteralPath $seqFile) {
    $seen = ([IO.File]::ReadAllText($seqFile).Trim() -split ' ')
    if ($seen[0] -match '^[0-9]+$') {
      if ([int64]$seq -lt [int64]$seen[0]) { Fail "the manifest's sequence $seq is older than $($seen[0]), already installed: refusing a replay" }
      if ([int64]$seq -eq [int64]$seen[0] -and ($seen.Count -lt 2 -or $msha -ne $seen[1])) { Fail "a different manifest under sequence $seq, already installed: refusing it" }
    }
  }
  $installed = Join-Path $installDir "pill$exe"
  if (Test-Path -LiteralPath $installed) {
    $current = ''
    try { $current = ((& $installed --version 2>$null | Select-Object -First 1) -replace '^pill ', '').Trim() } catch { $current = '' }
    if ($current -match $versionPattern -and (Test-Older $version $current) -and -not $allow) {
      Fail "$version is older than $current, installed; pass -AllowDowngrade to go back"
    }
  }

  # 3. This system's tarball, checked against the manifest (and PILL_SHA256).
  if ($onWindows) {
    $os = 'windows'
    $arch = switch ($env:PROCESSOR_ARCHITECTURE) { 'AMD64' { 'x86_64' } 'ARM64' { 'aarch64' } default { Fail "no build for $($env:PROCESSOR_ARCHITECTURE)" } }
  } else {
    $os = switch (& uname -s) { 'Linux' { 'linux' } 'Darwin' { 'macos' } default { Fail 'no build for this system; see https://pill.dev/download' } }
    $arch = switch -regex (& uname -m) { '^(x86_64|amd64)$' { 'x86_64' } '^(aarch64|arm64)$' { 'aarch64' } default { Fail 'no build for this processor' } }
  }
  $line = $lines | Where-Object { $_.Contains("""os"":""$os"",""arch"":""$arch"",""kind"":""cli""") } | Select-Object -First 1
  if (-not $line -and $os -eq 'macos') { $line = $lines | Where-Object { $_.Contains('"os":"macos","arch":"universal","kind":"cli"') } | Select-Object -First 1 }
  if (-not $line) { Fail "release $version has no build for $os $arch" }
  $name = if ($line -match '"name":"([^"]*)"') { $Matches[1] } else { '' }
  $wantSha = if ($line -match '"sha256":"([0-9a-f]{64})"') { $Matches[1] } else { '' }
  $wantSize = if ($line -match '"size":([0-9]+)') { [int64]$Matches[1] } else { -1 }
  if ($name -notmatch '^pill-v[0-9A-Za-z.-]+-(linux|macos|windows)-(x86_64|aarch64|universal)\.tar\.gz$' -or -not $wantSha -or $wantSize -lt 0) {
    Fail "the manifest's entry for $os $arch is unreadable"
  }
  $tarball = Join-Path $tmp $name
  if (-not (Fetch "$base/v$version/$name" $tarball)) {
    if (-not ($base -eq 'https://releases.pill.dev' -and (Fetch "$github/v$version/$name" $tarball))) { Fail "could not download $name" }
  }
  if ((Get-Item -LiteralPath $tarball).Length -ne $wantSize) { Fail "$name is not the size the manifest says: refusing to install" }
  $gotSha = Sha256 $tarball
  if ($gotSha -ne $wantSha) { Fail "$name does not match the manifest's SHA-256: refusing to install" }
  if ($env:PILL_SHA256 -and $gotSha -ne $env:PILL_SHA256.ToLowerInvariant()) { Fail "$name does not match PILL_SHA256: refusing to install" }

  # 4. Only now unpacked, checked, and moved into place.
  $top = $name.Substring(0, $name.Length - '.tar.gz'.Length)
  # Windows' own tar, by its whole path: never one of that name found first.
  $tar = if ($onWindows) { Join-Path $env:SystemRoot 'System32\tar.exe' } else { 'tar' }
  foreach ($entry in (& $tar -tzf $tarball)) {
    $e = $entry.TrimEnd('/')
    if (-not ($e -eq $top -or $e.StartsWith("$top/")) -or $e.Contains('..')) { Fail "$name holds a path outside $top/" }
  }
  if ($LASTEXITCODE -ne 0) { Fail "could not read $name" }
  # Nor does a link in it lead out, as install.sh's safe_tarball says.
  $lang = $env:LC_ALL
  $env:LC_ALL = 'C'
  try { $listed = @(& $tar -tvzf $tarball); $listedOk = $LASTEXITCODE -eq 0 } finally { $env:LC_ALL = $lang }
  if (-not $listedOk) { Fail "could not read $name" }
  foreach ($entry in $listed) { if (-not (Test-SafeEntry $entry $top)) { Fail "$name holds a link that leads out of it, or something that is no file, folder or link" } }
  $x = Join-Path $tmp 'x'
  New-Item -ItemType Directory -Path $x | Out-Null
  & $tar -xzf $tarball -C $x
  if ($LASTEXITCODE -ne 0) { Fail "could not unpack $name" }
  $src = Join-Path $x $top
  $staged = Join-Path $src "pill$exe"
  if (-not (Test-Path -LiteralPath $staged)) { Fail "$name has no pill program" }
  $says = try { (& $staged --version 2>$null | Select-Object -First 1) } catch { '' }
  if ($says -ne "pill $version") { Fail "the downloaded pill does not say it is $version" }
  New-Item -ItemType Directory -Force -Path $installDir, $pillHome | Out-Null
  foreach ($bin in 'pill', 'pill-hub', 'pill-node', 'pill-gateway', 'pill-watchdog', 'pill-dictation-worker', 'pill-shim', 'pill-printenv', 'pill-zoho-cliq', 'pill-dropbox-sign', 'pill-quickbooks', 'pill-vm-krun', 'pill-vm-net', 'pill-sendblue', 'pill-linq', 'pill-photon', 'pill-whatsapp', 'pill-telegram', 'pill-sandbox-boat', 'pill-sandbox-instabox', 'pill-sandbox-daytona', 'pill-sandbox-e2b', 'pill-sandbox-boxd', 'pill-sandbox-sprites', 'pill-sandbox-modal', 'pill-sandbox-blaxel', 'pill-sandbox-morph') {
    $from = Join-Path $src "$bin$exe"
    if (-not (Test-Path -LiteralPath $from)) { continue }
    $next = Join-Path $installDir ".$bin$exe.new.$PID"
    Copy-Item -LiteralPath $from -Destination $next
    if (-not $onWindows) { & chmod 755 $next }
    Move-Item -LiteralPath $next -Destination (Join-Path $installDir "$bin$exe") -Force
  }
  # Windows' Isolated VM: libkrun's DLLs beside pill-vm-krun, where it looks
  # for them, and the notices of what it is made of.
  foreach ($file in 'krun.dll', 'libkrunfw.dll', 'LICENSES-pill-vm-net.txt', 'lib/LICENSE-libkrun', 'lib/NOTICE-libkrun') {
    $from = Join-Path $src $file
    if (-not $onWindows -or -not (Test-Path -LiteralPath $from)) { continue }
    $dest = Join-Path $installDir $file
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
    $next = "$dest.new.$PID"
    Copy-Item -LiteralPath $from -Destination $next
    Move-Item -LiteralPath $next -Destination $dest -Force
  }
  $share = Join-Path (Split-Path -Parent $installDir) 'share/pill'
  # cua is Cua Driver (bundled from trycua/cua, MIT): Pill's own copy, in
  # share/pill/cua where pill-node looks, never in $installDir, where a
  # person's own cua-driver may be on PATH.
  foreach ($dir in 'app', 'harnesses', 'plugins', 'cua') {
    $from = Join-Path $src $dir
    if (-not (Test-Path -LiteralPath $from -PathType Container)) { continue }
    New-Item -ItemType Directory -Force -Path $share | Out-Null
    $next = Join-Path $share ".$dir.new.$PID"; $old = Join-Path $share ".$dir.old.$PID"; $dest = Join-Path $share $dir
    Copy-Item -LiteralPath $from -Destination $next -Recurse
    if ($dir -eq 'cua' -and -not $onWindows) {
      # cua-cursor-theme: only a release with a cua-driver before 0.87.0 has it.
      foreach ($b in 'cua-driver', 'cua-cursor-theme') { $p = Join-Path $next $b; if (Test-Path -LiteralPath $p) { & chmod 755 $p } }
    }
    if (Test-Path -LiteralPath $dest) { Move-Item -LiteralPath $dest -Destination $old }
    Move-Item -LiteralPath $next -Destination $dest
    if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force }
  }
  $says = try { (& $installed --version 2>$null | Select-Object -First 1) } catch { '' }
  if ($says -ne "pill $version") { Fail "the installed pill does not say it is $version" }
  $seqNext = Join-Path $pillHome ".manifest_seq.$PID"
  [IO.File]::WriteAllText($seqNext, "$seq $msha`n")
  Move-Item -LiteralPath $seqNext -Destination $seqFile -Force
  Write-Output "pill $version installed in $installDir"
  $sep = [IO.Path]::PathSeparator
  if (-not (($env:PATH -split [regex]::Escape($sep)) -contains $installDir)) { Write-Output "Add $installDir to your PATH to run pill." }
} finally {
  Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
