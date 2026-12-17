$ErrorActionPreference = 'Stop'
foreach ($module in 'source', 'syntax') {
    $code = Get-Content -Raw -Encoding utf8 "$PSScriptRoot/../../crates/$module/src/lib.rs"
    $code.Replace('#![no_std]', '').Replace('use ruvex_source::Span;', 'use crate::Span;') |
        Set-Content -Encoding utf8 "$PSScriptRoot/src/$module.rs"
}
