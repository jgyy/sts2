using System;
using System.Collections.Generic;
using System.Net;
using System.Text;
using System.Text.Json;
using Godot;

namespace STS2_MCP;

// sts2bot's own requests to the bridge: session settings the bot sends when it connects (animation speed, cheaper
// graphics, the clock's speed, how many frames are drawn) and the ascension on the character select screen.
public static partial class McpMod
{
    // --headless (the bot starts the game with STS2BOT_MUTE=1): every master volume the game sets, the saved one at start-up
    // included, becomes zero. FMOD runs as ever (without an audio device its sound banks did not load) and the saved volume
    // is left alone.
    private static void MuteIfAsked(HarmonyLib.Harmony harmony)
    {
        if (System.Environment.GetEnvironmentVariable("STS2BOT_MUTE") != "1")
            return;
        var type = HarmonyLib.AccessTools.TypeByName("MegaCrit.Sts2.Core.Nodes.Audio.NAudioManager");
        var method = type == null ? null : HarmonyLib.AccessTools.Method(type, "SetMasterVol");
        if (method == null)
        {
            GD.Print("[STS2 MCP] Mute skipped: NAudioManager.SetMasterVol not found");
            return;
        }
        harmony.Patch(method, prefix: new HarmonyLib.HarmonyMethod(typeof(McpMod), nameof(ZeroVolume)));
        GD.Print("[STS2 MCP] Muted: the master volume is held at zero");
    }

    private static void ZeroVolume(ref float volume) => volume = 0f;

    /// <summary>True when `action` was one of the bot's own and has been answered.</summary>
    private static bool TryHandleBotAction(string action, Dictionary<string, JsonElement> parsed, HttpListenerResponse response)
    {
        // sts2bot: set the animation speed for this session ("normal", "fast", "instant").
        // Same effect as the Fast Mode / Instant Mode tickboxes in Settings.
        if (action == "set_fast_mode")
        {
            try
            {
                var mode = parsed.TryGetValue("mode", out var modeElem) ? modeElem.GetString() ?? "" : "";
                var resultTask = RunOnMainThread(() =>
                {
                    if (!Enum.TryParse<MegaCrit.Sts2.Core.Settings.FastModeType>(mode, true, out var fastMode) ||
                        !Enum.IsDefined(typeof(MegaCrit.Sts2.Core.Settings.FastModeType), fastMode))
                        return Error($"Unknown fast mode: {mode}. Use: " +
                            string.Join(", ", Enum.GetNames(typeof(MegaCrit.Sts2.Core.Settings.FastModeType))).ToLowerInvariant());
                    var prefs = MegaCrit.Sts2.Core.Saves.SaveManager.Instance?.PrefsSave;
                    if (prefs == null)
                        return Error("Preferences are not loaded yet");
                    prefs.FastMode = fastMode;
                    return new Dictionary<string, object?>
                    {
                        ["status"] = "ok",
                        ["message"] = $"Fast mode set to {fastMode.ToString().ToLowerInvariant()}",
                        ["fast_mode"] = fastMode.ToString().ToLowerInvariant()
                    };
                });
                SendJson(response, resultTask.GetAwaiter().GetResult());
            }
            catch (Exception ex)
            {
                SendError(response, 500, $"Setting fast mode failed: {ex.Message}");
            }
            return true;
        }

        // sts2bot: cheaper rendering for unattended play. Requests are answered once per
        // rendered frame, so a faster frame rate makes every request faster. Applies to
        // this session only; the saved graphics settings are not touched.
        if (action == "set_light_graphics")
        {
            try
            {
                int width = parsed.TryGetValue("width", out var wElem) && wElem.TryGetInt32(out var w) ? w : 960;
                int height = parsed.TryGetValue("height", out var hElem) && hElem.TryGetInt32(out var h) ? h : 540;
                bool maximize = parsed.TryGetValue("maximize", out var mElem) && mElem.ValueKind == System.Text.Json.JsonValueKind.True;
                bool fullscreen = parsed.TryGetValue("fullscreen", out var fElem) && fElem.ValueKind == System.Text.Json.JsonValueKind.True;
                var resultTask = RunOnMainThread(() =>
                {
                    var tree = (SceneTree)Engine.GetMainLoop();
                    double before = Engine.GetFramesPerSecond();
                    tree.Root.Msaa2D = Viewport.Msaa.Disabled;
                    tree.Root.Msaa3D = Viewport.Msaa.Disabled;
                    DisplayServer.WindowSetVsyncMode(DisplayServer.VSyncMode.Disabled);
                    Engine.MaxFps = 0;
                    if (fullscreen)
                    {
                        // sts2bot: borderless full screen at the desktop's size (asked for on 2026-11-24).
                        DisplayServer.WindowSetMode(DisplayServer.WindowMode.Fullscreen);
                    }
                    else if (maximize)
                    {
                        DisplayServer.WindowSetMode(DisplayServer.WindowMode.Maximized);
                    }
                    else if (width >= 320 && height >= 180)
                    {
                        DisplayServer.WindowSetMode(DisplayServer.WindowMode.Windowed);
                        DisplayServer.WindowSetSize(new Vector2I(width, height));
                    }
                    return new Dictionary<string, object?>
                    {
                        ["status"] = "ok",
                        ["message"] = $"Light graphics on ({(fullscreen ? "full screen" : maximize ? "maximized" : $"{width}x{height}")}, no anti-aliasing, uncapped frame rate)",
                        ["maximized"] = maximize || fullscreen,
                        ["fullscreen"] = fullscreen,
                        ["fps_before"] = before
                    };
                });
                SendJson(response, resultTask.GetAwaiter().GetResult());
            }
            catch (Exception ex)
            {
                SendError(response, 500, $"Setting light graphics failed: {ex.Message}");
            }
            return true;
        }

        // sts2bot: draw this many frames a second and only process the others (0: draw every frame; negative:
        // the screen's refresh rate), and what the frames come to (McpMod.Pace.cs). Applies to this session only.
        if (action == "set_render_fps" || action == "perf")
        {
            try
            {
                double fps = parsed.TryGetValue("fps", out var fpsElem) && fpsElem.TryGetDouble(out var f) ? f : 0.0;
                if (fps > 1000.0)
                {
                    SendError(response, 400, "fps must be 1000 at most");
                    return true;
                }
                bool set = action == "set_render_fps";
                var resultTask = RunOnMainThread(() =>
                {
                    if (set)
                        SetRenderFps(fps);
                    return new Dictionary<string, object?>(_perf) { ["render_fps"] = _renderFps };
                });
                SendJson(response, resultTask.GetAwaiter().GetResult());
            }
            catch (Exception ex)
            {
                SendError(response, 500, $"{action} failed: {ex.Message}");
            }
            return true;
        }

        // sts2bot: run the whole game clock faster (animations, timers, delays between enemy moves).
        // Applies to this session only.
        if (action == "set_time_scale")
        {
            try
            {
                double scale = parsed.TryGetValue("scale", out var sElem) && sElem.TryGetDouble(out var sc) ? sc : 1.0;
                if (scale < 0.25 || scale > 100.0)
                {
                    SendError(response, 400, "scale must be between 0.25 and 100");
                    return true;
                }
                var resultTask = RunOnMainThread(() =>
                {
                    double before = Engine.TimeScale;
                    Engine.TimeScale = scale;
                    return new Dictionary<string, object?>
                    {
                        ["status"] = "ok",
                        ["message"] = $"Time scale {scale}",
                        ["scale_before"] = before
                    };
                });
                SendJson(response, resultTask.GetAwaiter().GetResult());
            }
            catch (Exception ex)
            {
                SendError(response, 500, $"Setting the time scale failed: {ex.Message}");
            }
            return true;
        }

        // sts2bot: choose the ascension level on the singleplayer character select screen.
        if (action == "set_ascension")
        {
            try
            {
                int level = parsed.TryGetValue("level", out var levelElem) && levelElem.TryGetInt32(out var parsedLevel) ? parsedLevel : -1;
                var resultTask = RunOnMainThread(() =>
                {
                    var tree = (SceneTree)Engine.GetMainLoop();
                    var charSelect = FindModeScreen(tree.Root);
                    if (charSelect == null)
                        return Error("Not on the character select screen");
                    var lobby = LobbyOf(charSelect);
                    if (lobby == null)
                        return Error("Character select has no lobby yet");
                    if (level < 0 || level > lobby.MaxAscension)
                        return Error($"Ascension {level} is not available (max {lobby.MaxAscension})");
                    lobby.SyncAscensionChange(level);
                    return new Dictionary<string, object?>
                    {
                        ["status"] = "ok",
                        ["message"] = $"Ascension set to {lobby.Ascension}",
                        ["ascension"] = lobby.Ascension,
                        ["max_ascension"] = lobby.MaxAscension
                    };
                });
                SendJson(response, resultTask.GetAwaiter().GetResult());
            }
            catch (Exception ex)
            {
                SendError(response, 500, $"Setting ascension failed: {ex.Message}");
            }
            return true;
        }

        // sts2bot: the mouse pointer (set_mouse; and, with it on, every other action shown before it is done).
        return TryHandleMouseAction(action, parsed, response);
    }
}

/// <summary>Where a state request's time goes on the main thread (sts2bot): section totals, printed every 400 builds.</summary>
internal static class Prof
{
    private static readonly Dictionary<string, double[]> _t = new();
    private static int _builds;

    internal static T Time<T>(string key, Func<T> f)
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        try { return f(); }
        finally { Add(key, sw.Elapsed.TotalMilliseconds); }
    }

    internal static void Add(string key, double ms)
    {
        if (!_t.TryGetValue(key, out var v)) _t[key] = v = new double[3];
        v[0] += ms; v[1] += 1; v[2] = Math.Max(v[2], ms);
    }

    internal static Dictionary<string, object?> Build(Func<Dictionary<string, object?>> build)
    {
        var state = Time("build", build);
        if (++_builds % 400 == 0)
        {
            var sb = new StringBuilder("[STS2 MCP] state build ms over 400 (total/calls, mean, max): ");
            foreach (var kv in _t)
                sb.Append($"{kv.Key} {kv.Value[0]:F0}/{kv.Value[1]:F0} {kv.Value[0] / Math.Max(1, kv.Value[1]):F2} {kv.Value[2]:F1}; ");
            GD.Print(sb.ToString());
            _t.Clear();
        }
        return state;
    }
}

