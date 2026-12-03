// Loads the C# app's default presets and records, for every preset the app hands straight to ffmpeg,
// the exact ffmpeg arguments it builds. Writes the presets as TOML and the arguments as golden JSON
// for the Rust port (crates/morvio-core). Run from the repo root after a Release x64 build of the app.

using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using CommunityToolkit.Mvvm.DependencyInjection;
using MorvioConverter;
using MorvioConverter.ConversionJobs;
using MorvioConverter.Services;

internal static class Program
{
    private const BindingFlags Any = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;

    // Output types the C# ConversionJobFactory routes to ConversionJob_FFMPEG directly
    // (Gif too, for video inputs). Ico and image-to-gif go through ImageMagick first: step 2.
    private static readonly OutputType[] FfmpegTypes =
    {
        OutputType.Aac, OutputType.Avi, OutputType.Flac, OutputType.Gif, OutputType.Mkv,
        OutputType.Mp3, OutputType.Mp4, OutputType.Ogg, OutputType.Ogv, OutputType.Wav, OutputType.Webm,
    };

    private static readonly string[] FloatKeys = { "ImageScale", "ImageRotation", "VideoScale", "VideoRotation" };
    private static readonly string[] IntKeys =
    {
        "AudioBitrate", "AudioChannelCount", "ImageQuality", "ImageMaximumSize", "VideoQuality", "VideoFramesPerSecond",
    };
    private static readonly string[] BoolKeys = { "ImageClampSizePowerOf2", "EnableAudio", "EnableVideo", "EnableFFMPEGCustomCommand" };

    [STAThread]
    private static int Main(string[] args)
    {
        CultureInfo.DefaultThreadCurrentCulture = CultureInfo.InvariantCulture;
        _ = new System.Windows.Application(); // ConversionJob.State dispatches through Application.Current.
        string settingsPath = args.Length > 0 ? args[0] : @"Application\MorvioConverter\Settings.default.xml";
        string tomlPath = args.Length > 1 ? args[1] : @"crates\morvio-core\presets\default.toml";
        string jsonPath = args.Length > 2 ? args[2] : @"crates\morvio-core\tests\golden\ffmpeg.json";

        var settingsService = new StubSettingsService();
        Ioc.Default.ConfigureServices(new StubServiceProvider(settingsService));

        XmlHelpers.LoadFromFile("Settings", settingsPath, out Settings settings);
        List<ConversionPreset> presets = settings.ConversionPresets.ToList();

        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(tomlPath)));
        File.WriteAllText(tomlPath, ToToml(presets), new UTF8Encoding(false));

        string tempPath = Path.GetTempPath();
        var entries = new List<string>();
        foreach (ConversionPreset preset in presets.Where(p => FfmpegTypes.Contains(p.OutputType)))
        {
            string outputExt = preset.OutputType.ToString().ToLowerInvariant();
            string inputExt = preset.InputTypes.FirstOrDefault(ext =>
                ext != "cda" && ext != outputExt &&
                (preset.OutputType != OutputType.Gif || Helpers.GetExtensionCategory(ext) == Helpers.InputCategoryNames.Video));
            if (inputExt == null)
            {
                Console.Error.WriteLine($"skip {preset.FullName}: no ffmpeg input type");
                continue;
            }

            bool h264 = preset.OutputType == OutputType.Mp4 || preset.OutputType == OutputType.Mkv;
            var modes = h264
                ? new[] { Helpers.HardwareAccelerationMode.Off, Helpers.HardwareAccelerationMode.CUDA, Helpers.HardwareAccelerationMode.AMF }
                : new[] { Helpers.HardwareAccelerationMode.Off };

            foreach (Helpers.HardwareAccelerationMode mode in modes)
            {
                settingsService.Settings.HardwareAccelerationMode = mode;
                string input = @"C:\golden-in\input." + inputExt;
                string output = preset.GenerateOutputFilePath(input, 1, 1);

                var job = new ConversionJob_FFMPEG(preset, input);
                typeof(ConversionJob).GetProperty("OutputFilePaths", Any).SetValue(job, new[] { output });
                typeof(ConversionJob_FFMPEG).GetMethod("FillFFMpegArgumentsList", Any).Invoke(job, null);
                var passes = (IEnumerable)typeof(ConversionJob_FFMPEG).GetField("ffmpegArgumentStringByPass", Any).GetValue(job);

                var passJson = new List<string>();
                foreach (object pass in passes)
                {
                    string Field(string name) => (string)pass.GetType().GetField(name).GetValue(pass) ?? string.Empty;
                    string Normalize(string s) => s.Replace(output, "{output}").Replace(input, "{input}").Replace(tempPath, "{temp}/");
                    passJson.Add($"{{\"name\": {Json(Field("Name"))}, \"args\": {Json(Normalize(Field("Arguments")))}, \"file_to_delete\": {Json(Normalize(Field("FileToDelete")))}}}");
                }

                entries.Add($"  {{\"preset\": {Json(preset.FullName)}, \"input_ext\": {Json(inputExt)}, \"hw_accel\": {Json(mode.ToString())}, \"passes\": [{string.Join(", ", passJson)}]}}");
            }
        }

        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(jsonPath)));
        File.WriteAllText(jsonPath, "[\n" + string.Join(",\n", entries) + "\n]\n", new UTF8Encoding(false));
        Console.WriteLine($"{presets.Count} presets -> {tomlPath}; {entries.Count} golden cases -> {jsonPath}");
        return 0;
    }

    private static string ToToml(List<ConversionPreset> presets)
    {
        var sb = new StringBuilder();
        sb.Append("# Default presets, generated by tools/golden-harvest from the C# app's Settings.default.xml.\n");
        sb.Append("# Setting values mirror the C# app; a missing setting means 0, false or the first enum value.\n");
        foreach (ConversionPreset preset in presets)
        {
            sb.Append("\n[[preset]]\n");
            sb.Append($"name = {Toml(preset.FullName)}\n");
            sb.Append($"output = {Toml(preset.OutputType.ToString().ToLowerInvariant())}\n");
            sb.Append($"inputs = [{string.Join(", ", preset.InputTypes.Select(Toml))}]\n");
            sb.Append($"template = {Toml(preset.OutputFileNameTemplate ?? string.Empty)}\n");
            sb.Append($"post_action = {Toml(SnakeCase(preset.InputPostConversionAction.ToString()))}\n");
            sb.Append("\n[preset.settings]\n");
            foreach (KeyValuePair<string, string> setting in preset.Settings.OrderBy(s => s.Key, StringComparer.Ordinal))
            {
                sb.Append($"{SnakeCase(setting.Key)} = {TomlValue(setting.Key, setting.Value)}\n");
            }
        }

        return sb.ToString();
    }

    private static string TomlValue(string key, string value)
    {
        if (BoolKeys.Contains(key))
        {
            return bool.Parse(value) ? "true" : "false";
        }

        if (IntKeys.Contains(key))
        {
            return int.Parse(value, CultureInfo.InvariantCulture).ToString(CultureInfo.InvariantCulture);
        }

        if (FloatKeys.Contains(key))
        {
            string f = float.Parse(value, CultureInfo.InvariantCulture).ToString("R", CultureInfo.InvariantCulture);
            return f.Contains('.') || f.Contains('E') ? f : f + ".0";
        }

        return Toml(value);
    }

    // "FFMPEGCustomCommand" -> "ffmpeg_custom_command", "ImageClampSizePowerOf2" -> "image_clamp_size_power_of2".
    private static string SnakeCase(string name)
    {
        var sb = new StringBuilder();
        for (int i = 0; i < name.Length; i++)
        {
            char c = name[i];
            bool boundary = i > 0 && char.IsUpper(c) &&
                (char.IsLower(name[i - 1]) || (i + 1 < name.Length && char.IsLower(name[i + 1])));
            if (boundary)
            {
                sb.Append('_');
            }

            sb.Append(char.ToLowerInvariant(c));
        }

        return sb.ToString();
    }

    private static string Toml(string s) => Quote(s);

    private static string Json(string s) => Quote(s);

    // Basic-string quoting valid for both TOML and JSON.
    private static string Quote(string s)
    {
        var sb = new StringBuilder("\"");
        foreach (char c in s)
        {
            switch (c)
            {
                case '"': sb.Append("\\\""); break;
                case '\\': sb.Append("\\\\"); break;
                case '\n': sb.Append("\\n"); break;
                case '\r': sb.Append("\\r"); break;
                case '\t': sb.Append("\\t"); break;
                default:
                    if (c < 0x20)
                    {
                        sb.Append($"\\u{(int)c:x4}");
                    }
                    else
                    {
                        sb.Append(c);
                    }

                    break;
            }
        }

        return sb.Append('"').ToString();
    }

    private sealed class StubSettingsService : ISettingsService
    {
        public Settings Settings { get; } = new Settings();

        public bool PostInstallationInitialization() => true;

        public void SaveSettings()
        {
        }

        public void RevertSettings()
        {
        }
    }

    private sealed class StubServiceProvider : IServiceProvider
    {
        private readonly ISettingsService settingsService;

        public StubServiceProvider(ISettingsService settingsService) => this.settingsService = settingsService;

        public object GetService(Type serviceType) => serviceType == typeof(ISettingsService) ? this.settingsService : null;
    }
}
