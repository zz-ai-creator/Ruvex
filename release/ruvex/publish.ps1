param([switch]$Publish)
$ErrorActionPreference = 'Stop'
$pin = Get-Content -LiteralPath "$PSScriptRoot/../../rust-toolchain.toml" -Raw
if ($pin -notmatch '(?m)^channel\s*=\s*"(\d+\.\d+\.\d+)"\s*$') {
    throw 'Expected a pinned Rust toolchain'
}
$toolchain = "+" + $Matches[1]
$stage = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("ruvex-" + [guid]::NewGuid()))
foreach ($item in 'Cargo.toml','Cargo.lock','README.md','LICENSE','src') {
    Copy-Item -LiteralPath "$PSScriptRoot/$item" -Destination $stage.FullName -Recurse
}
Push-Location $stage.FullName
try {
    cargo $toolchain test --locked
    if ($LASTEXITCODE) { throw 'Tests failed' }
    cargo $toolchain publish --locked --dry-run --registry crates-io
    if ($LASTEXITCODE) { throw 'Publish check failed' }
    $dest = New-Item -ItemType Directory -Force "$PSScriptRoot/target/package"
    Copy-Item target/package/*.crate $dest.FullName -Force
    if ($Publish) {
        cargo $toolchain publish --locked --registry crates-io
        if ($LASTEXITCODE) { throw 'Publish failed' }
    }
} finally {
    Pop-Location
    if ($stage.Parent.FullName -eq [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') -and $stage.Name -match '^ruvex-[0-9a-f-]{36}$') {
        Remove-Item -LiteralPath $stage.FullName -Recurse -Force
    }
}
