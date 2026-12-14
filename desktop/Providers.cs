using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Net.Http;
using System.Security.Cryptography;
using System.Threading;
using System.Threading.Tasks;

// Windows x64 provider files from the pinned LarpCity 1.3.1 FULL release.
// No executables, scripts or replacement shaders are imported from that archive.
internal static class Providers
{
    const string Asset = "larp-v1.3.1-windows-FULL.zip";
    const string Download = "https://github.com/larpcity/larp/releases/download/v1.3.1/" + Asset;
    const long FullSize = 133940605;
    const string FullHash = "646510D49837CAD8B7EFC6ADB5B48A7E1ABCAD36DA95A07BEE05CDE66E6DD7A8";
    const int BufferSize = 131072;
    static readonly string[] Pins = {
        "70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0 4874024 D3D12/D3D12Core.dll",
        "3140822F550003D322B0A0681E0C40AF7364C561296A1D7EEB96B3258C9CD32D 5832504 D3D12/d3d12SDKLayers.dll",
        "D00B5B0AB29C3CA101B70C3A5ECB3A01B7EF33766A3383A28A18623083E6123E 58956912 dlss/nvngx_dlss.dll",
        "B49435AE346F227FEAFE7BBE937D88277EA0EE7323975EC06488F377FDB46CEE 48343664 dlss/nvngx_dlssd.dll",
        "8D59D49B36410DD6B62FEF2503A5871D347415BD85D943FA0848563A95DD50C7 7506544 dlss/nvngx_dlssg.dll",
        "E6843252F58B0341A0D80F6A20BC0D840643EE95BC48C22CAC08745344577BB6 29679376 fsr/amd_fidelityfx_framegeneration_dx12.dll",
        "E2191D3C0828BE45EB8AFFD4E3EC0378F2293ADC345B772A7170EDCF3B021ECB 39184 fsr/amd_fidelityfx_loader_dx12.dll",
        "AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE 57664272 fsr/amd_fidelityfx_upscaler_dx12.dll",
        "DEF46AA6A8F72F27BAFAC0C43334419486A4D1DCDB6C479A8EF7034B3E1FA4CB 553552 msvcp140.dll",
        "184146852727A9DB4EEA06178716BEC3CDBB1015C911F6B0F915B184AD7775B2 123472 vcruntime140.dll",
        "E6BFB3662AB4B1969A73441DBE35C96D51441B6BFF8CF1FE7430BD5B246CA605 47264 vcruntime140_1.dll"
    };

    static void CheckManifest(string manifest)
    {
        var remaining = new HashSet<string>(Pins, StringComparer.Ordinal);
        using (var lines = new StringReader(manifest))
        {
            string line;
            while ((line = lines.ReadLine()) != null)
            {
                line = line.Trim().TrimStart('\uFEFF').Replace('\\', '/');
                if (line.EndsWith(".dll", StringComparison.OrdinalIgnoreCase) && !remaining.Remove(line))
                    throw new InvalidDataException("The provider manifest contains an unknown or repeated library.");
            }
        }
        if (remaining.Count != 0) throw new InvalidDataException("The provider manifest is incomplete.");
    }

    static string Digest(Stream stream)
    {
        using (var sha = SHA256.Create()) return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "");
    }

    static void CheckArchive(FileStream file)
    {
        file.Position = 0;
        if (file.Length != FullSize || Digest(file) != FullHash)
            throw new InvalidDataException("Choose the original LarpCity 1.3.1 Windows FULL archive. The size or fingerprint differs.");
        file.Position = 0;
    }

    static string LocalFile(string root, string name)
    {
        string path = Path.Combine(root, name.Replace('/', Path.DirectorySeparatorChar));
        Disk.Local(path);
        return path;
    }

    static void MakeDirectory(string path)
    {
        Disk.Local(path);
        Directory.CreateDirectory(path);
        Disk.Local(path);
    }

    static Stream Input(ZipArchive archive, string source, string name, long size)
    {
        if (archive != null)
        {
            ZipArchiveEntry entry = archive.GetEntry("Larp/bin/" + name);
            if (entry == null || entry.Length != size)
                throw new InvalidDataException("Missing or incomplete provider file " + name);
            return entry.Open();
        }
        string path = LocalFile(source, name);
        if (!File.Exists(path) || new FileInfo(path).Length != size)
            throw new InvalidDataException("Choose the matching LarpCity bin folder. Missing or incomplete " + name);
        return new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
    }

    // The caller owns the empty staging area. Do a complete read-only pass before
    // writing anything, keeping every source file open against writes until done.
    public static void Copy(string source, string runtime, string manifest)
    {
        CheckManifest(manifest);
        Disk.Local(source);
        if (runtime != null) Disk.Local(runtime);
        var locked = new List<FileStream>();
        try
        {
            FileStream file = null;
            if (!Directory.Exists(source))
            {
                file = new FileStream(source, FileMode.Open, FileAccess.Read, FileShare.Read);
                locked.Add(file);
                CheckArchive(file);
            }
            using (var archive = file == null ? null : new ZipArchive(file, ZipArchiveMode.Read, true))
            {
                foreach (string pin in Pins)
                {
                    string[] fields = pin.Split(' ');
                    long size = long.Parse(fields[1], CultureInfo.InvariantCulture);
                    string name = fields[2];
                    if (runtime != null)
                    {
                        string output = LocalFile(runtime, name);
                        if (File.Exists(output) || Directory.Exists(output))
                            throw new IOException("An existing file would be replaced. Choose a new installation folder.");
                    }
                    Stream input = Input(archive, source, name, size);
                    if (archive == null) locked.Add((FileStream)input);
                    try
                    {
                        if (Digest(input) != fields[0]) throw new InvalidDataException("Fingerprint mismatch for " + name);
                    }
                    finally { if (archive != null) input.Dispose(); }
                }
                if (runtime == null) return;
                for (int i = 0; i < Pins.Length; ++i)
                {
                    string[] fields = Pins[i].Split(' ');
                    string name = fields[2];
                    long size = long.Parse(fields[1], CultureInfo.InvariantCulture);
                    string path = LocalFile(runtime, name);
                    MakeDirectory(Path.GetDirectoryName(path));
                    Disk.Local(path);
                    using (Stream input = archive == null ? (Stream)locked[i] : Input(archive, source, name, size))
                    using (var output = new FileStream(path, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None))
                    {
                        if (archive == null) input.Position = 0;
                        input.CopyTo(output, BufferSize);
                        output.Flush(true);
                        output.Position = 0;
                        if (output.Length != size || Digest(output) != fields[0])
                            throw new InvalidDataException("Could not verify the installed copy of " + name);
                    }
                }
            }
        }
        finally { foreach (FileStream handle in locked) handle.Dispose(); }
    }

    static bool AllowedRedirect(Uri next)
    {
        if (next == null || !next.IsAbsoluteUri || next.Scheme != Uri.UriSchemeHttps || !next.IsDefaultPort ||
            next.UserInfo.Length != 0 || next.Fragment.Length != 0 || !next.IsWellFormedOriginalString()) return false;
        string host = next.IdnHost;
        return host == "release-assets.githubusercontent.com" || host == "objects.githubusercontent.com" ||
               host == "github-releases.githubusercontent.com";
    }

    static async Task Transfer(FileStream dest, IProgress<int> progress, CancellationToken token)
    {
        var handler = new HttpClientHandler {
            AllowAutoRedirect = false, UseCookies = false, UseDefaultCredentials = false,
            Credentials = null, PreAuthenticate = false, AutomaticDecompression = DecompressionMethods.None
        };
        using (var client = new HttpClient(handler))
        {
            client.Timeout = TimeSpan.FromSeconds(45);
            client.DefaultRequestHeaders.UserAgent.ParseAdd("VIVI-o7-Setup/1.0");
            Uri uri = new Uri(Download);
            for (int hop = 0; hop <= 3; ++hop)
            {
                using (var reply = await client.GetAsync(uri, HttpCompletionOption.ResponseHeadersRead, token).ConfigureAwait(false))
                {
                    int status = (int)reply.StatusCode;
                    if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308)
                    {
                        Uri next = reply.Headers.Location;
                        if (!AllowedRedirect(next)) throw new InvalidDataException("Unexpected release download address.");
                        uri = next;
                        continue;
                    }
                    long? size = reply.Content.Headers.ContentLength;
                    if (status != 200 || (size.HasValue && size.Value != FullSize))
                        throw new InvalidDataException("The expected LarpCity release is unavailable. Choose a verified local copy.");
                    // Framework response streams do not always honour a cancelled read.
                    using (token.Register(reply.Dispose))
                    using (var body = await reply.Content.ReadAsStreamAsync().ConfigureAwait(false))
                    {
                        var bytes = new byte[BufferSize];
                        long total = 0;
                        int previous = -1;
                        while (true)
                        {
                            token.ThrowIfCancellationRequested();
                            int count = await body.ReadAsync(bytes, 0, bytes.Length, token).ConfigureAwait(false);
                            if (count == 0) break;
                            if (count > FullSize - total) throw new InvalidDataException("The download exceeded its expected size.");
                            await dest.WriteAsync(bytes, 0, count, token).ConfigureAwait(false);
                            total += count;
                            int percent = (int)(total * 99 / FullSize);
                            if (progress != null && previous != percent) progress.Report(percent);
                            previous = percent;
                        }
                        if (total != FullSize) throw new InvalidDataException("The download ended early.");
                        return;
                    }
                }
            }
            throw new InvalidDataException("Too many redirects during the release download.");
        }
    }

    public static async Task<string> Fetch(IProgress<int> progress, CancellationToken cancel)
    {
        cancel.ThrowIfCancellationRequested();
        string home = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        if (string.IsNullOrEmpty(home)) throw new IOException("Local application data is unavailable.");
        string folder = Path.Combine(home, "VIVI o7 Preview", "Downloads");
        MakeDirectory(folder);
        string path = LocalFile(folder, Asset);
        if (File.Exists(path))
        {
            await Task.Run(delegate {
                using (var existing = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read))
                    CheckArchive(existing);
            }, cancel).ConfigureAwait(false);
            cancel.ThrowIfCancellationRequested();
            if (progress != null) progress.Report(100);
            return path;
        }
        if (Directory.Exists(path)) throw new IOException("The release download path is already occupied.");
        string temp = LocalFile(folder, Guid.NewGuid().ToString("N") + ".partial");
        bool owned = false;
        using (var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancel))
        {
            timeout.CancelAfter(TimeSpan.FromMinutes(5));
            try
            {
                using (var output = new FileStream(temp, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None, BufferSize, true))
                {
                    owned = true;
                    await Transfer(output, progress, timeout.Token).ConfigureAwait(false);
                    timeout.Token.ThrowIfCancellationRequested();
                    output.Flush(true);
                    CheckArchive(output);
                }
                timeout.Token.ThrowIfCancellationRequested();
                Disk.Local(temp);
                Disk.Local(path);
                File.Move(temp, path);
                owned = false;
                if (progress != null) progress.Report(100);
                return path;
            }
            catch (Exception)
            {
                cancel.ThrowIfCancellationRequested();
                if (timeout.IsCancellationRequested) throw new TimeoutException("The release download timed out. Try again or select a local copy.");
                throw;
            }
            finally
            {
                if (owned)
                {
                    Disk.Local(temp);
                    File.Delete(temp);
                }
            }
        }
    }
}
