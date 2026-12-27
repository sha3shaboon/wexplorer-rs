# Install wexplorer for your account (it starts at your next sign-in):
#
#   irm https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/install.ps1 | iex
#
# This runs scripts/get.ps1 in Install mode: it downloads the latest release,
# checks it against the SHA-256 published with it (stopping if they
# differ), and runs the package's own installer. Read get.ps1 first if you like.
# WEX_GET_PS1 (a path to get.ps1) runs that copy instead, for tests.
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$get = if ($env:WEX_GET_PS1) {
    Get-Content -Raw $env:WEX_GET_PS1
} else {
    # Three tries: GitHub sometimes answers 5xx for a moment.
    for ($i = 1; ; $i++) {
        try { Invoke-RestMethod -UseBasicParsing 'https://raw.githubusercontent.com/sha3shaboon/wexplorer-rs/HEAD/scripts/get.ps1'; break }
        catch { if ($i -ge 3) { throw }; Start-Sleep -Seconds (2 * $i) }
    }
}
& ([scriptblock]::Create($get)) -Mode Install @args
