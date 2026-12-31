$ErrorActionPreference = 'Stop'
Push-Location "$PSScriptRoot/.."
try {
    $key = Join-Path $HOME '.tauri/NovaShell/updater.key'
    if (!(Test-Path -LiteralPath $key) -or !(Test-Path -LiteralPath "$key.dpapi")) {
        throw 'Missing local updater signing key or DPAPI password.'
    }
    $secret = ConvertTo-SecureString ([IO.File]::ReadAllText("$key.dpapi"))
    $env:TAURI_SIGNING_PRIVATE_KEY = [IO.File]::ReadAllText($key).Trim()
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = [Net.NetworkCredential]::new('', $secret).Password
    npm.cmd run package -- --config src-tauri/tauri.release.conf.json
    if ($LASTEXITCODE) { throw 'Signed packaging failed.' }
} finally {
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY,Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue
    Pop-Location
}
