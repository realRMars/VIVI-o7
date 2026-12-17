# Building VIVI o7 1.3.0

For normal installation use [the wizard](INSTALL.md). This page is for developers. All build steps are independent of commercial files, saves, installed drivers' caches and test recordings.

## Runtime source

This checkout contains a [source overlay](source/). A complete build also needs the external runtime source at tag `v1.3.1`, commit `01a5913403c77f5f86823079791e963f92998daf`. [SOURCE.json](SOURCE.json) identifies the repository, revision and checksums for the overlay files, including third-party notices. Apply the overlay only to a clean copy of that revision. Keep all other files in place.

Use Windows x64, Git, Rust 1.98.1 for x86_64-pc-windows-msvc, Visual Studio C++ Build Tools and the Windows SDK with dxc.exe. Start with a clean directory. Use a short local path. The commands below assume PowerShell 7 in the root of this checkout.

```powershell
$ErrorActionPreference = 'Stop'
$meta = Get-Content -Raw .\SOURCE.json | ConvertFrom-Json
$work = Join-Path (Split-Path $PWD -Parent) 'vivi-build-130'
if (Test-Path -LiteralPath $work) { throw 'Choose a new destination.' }
git clone --branch v1.3.1 --depth 1 $meta.upstream $work
if ($LASTEXITCODE -or (git -C $work rev-parse HEAD) -cne $meta.upstream_commit) { throw 'Check the upstream revision.' }
foreach ($f in $meta.files) {
    $from = Join-Path .\source $f.path
    if ((Get-FileHash -LiteralPath $from).Hash -ne $f.sha256) { throw "Check $from" }
    $to = Join-Path $work $f.path
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
    Copy-Item -LiteralPath $from -Destination $to
}
Push-Location $work
try {
    # The single application folder in this overlay names both the package and binary.
    $entry = @($meta.files.path | Where-Object { $_ -cmatch '^apps/[^/]+/src/main\.rs$' })
    if ($entry.Count -ne 1) { throw 'Expected a single pinned runtime application.' }
    $runtime = $entry[0].Split('/')[1]
    cargo build --release --locked -p $runtime --bin $runtime
    if ($LASTEXITCODE) { throw 'Build failed.' }
} finally { Pop-Location }
```

The build compiles the community HLSL replacements into `target/shader-replace`. The executable normally appears under `target/release`. The 556 build used a populated offline Cargo cache, six jobs, local path remapping and a Windows SDK 10.0.26100.0 DXC. Compiler paths, tool versions, line endings and build metadata can change the binary fingerprint.

## Desktop and installer

[desktop](desktop/) includes the C# entry point, native session owner, setup wizard, complete PowerShell launcher and UI checks. The two artwork files are distributed in the [1.3.0 update ZIP](https://github.com/realRMars/VIVI-o7/releases/download/v1.3.0/VIVI-o7-win-x64.zip). The build script checks the archive fingerprint and takes only the icon and splash art from it. The runtime and shader binaries are built locally from source.

Use a fresh destination outside the checkout for each invocation. The build needs .NET Framework 4.8 and its x64 C# compiler. Use a disposable development environment for testing. Your local build uses the regular per-user profile path. Keep it separate from any profile you care about.

```powershell
$art = Join-Path $HOME 'Downloads\VIVI-o7-win-x64.zip'
.\desktop\Build.ps1 -Destination 'C:\Dev\vivi-verify' -ArtworkZip $art -VerifyOnly
.\desktop\Build.ps1 -Destination 'C:\Dev\vivi-local' -ArtworkZip $art
```

The full desktop build fetches its own copy of the pinned external source. It creates a separate per-user Windows CNG development signing key on first use. It updates the UI fingerprints, rebuilds the shader inventory, compiles the tray host, signs the update manifest, and embeds the verified bundle in `Output\VIVI-o7-Setup.exe`. The release signing key is private. Locally signed builds have a different trust root. Leave automatic updates off on local builds. To operate a fork, configure your own repository and trust root before distributing it.

[License](LICENSE) · [Source and license notices](CREDITS.md) · [Performance and verification](FINDINGS.md)
