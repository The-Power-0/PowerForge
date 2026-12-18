$ErrorActionPreference = 'Stop'
& node (Join-Path $PSScriptRoot 'brand.mjs') --generate
if ($LASTEXITCODE -ne 0) { throw 'Icon export failed. Check that Node, Inkscape and ImageMagick are on PATH.' }
