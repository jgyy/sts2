using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using Godot;
using HarmonyLib;

namespace STS2_MCP;

public static partial class McpMod
{
    // sts2bot: at a fast clock the game is only as quick as its frames are short. Every wait in the
    // game's own code ends on a frame, and a frame's step on the game clock (frame time x the time
    // scale) is what its animations and easings move by. Drawing is a large part of a frame, and a
    // screen shows 60 of them a second at best: with a render rate set, that many frames a second are
    // drawn and the others are only processed (RenderingServer.RenderLoopEnabled), so the game steps
    // several times between two pictures instead of once.
    private static double _renderFps;      // frames drawn a second (0: every frame)
    private static long _drawDue, _frameAt, _countedFrom; // Stopwatch ticks
    private static bool _frameDrawn;
    private static int _drawn, _frames, _slow;            // since _countedFrom
    private static long _drawnTicks, _worstTicks, _slowTicks, _jobTicksSum;
    private static TimeSpan _gcPause;
    private static readonly Dictionary<string, object?> _perf = new() { ["status"] = "ok" };
    private const double SlowFrameMs = 20.0;  // a frame this long shows as a hitch
    internal static long JobTicks;            // this frame's time in the bridge's own work (states, actions)

    // The screen's own refresh rate for a negative `fps` (60 where it is not known).
    private static void SetRenderFps(double fps)
    {
        if (fps < 0)
        {
            double screen = DisplayServer.ScreenGetRefreshRate();
            fps = screen > 0 ? Math.Round(screen) : 60.0;
        }
        _renderFps = fps;
    }

    private static void PaceRendering()
    {
        long now = Stopwatch.GetTimestamp();
        long took = _frameAt == 0 ? 0 : now - _frameAt; // the frame before this one
        double ms = 1000.0 / Stopwatch.Frequency;
        if (_frameDrawn)
            _drawnTicks += took;
        _worstTicks = Math.Max(_worstTicks, took);
        if (took * ms >= SlowFrameMs)
        {
            _slow++;
            _slowTicks += took;
        }
        _jobTicksSum += JobTicks;
        JobTicks = 0;
        // Draws are due on a steady beat, so a frame that ran late is made up for by the next one (no further back than that).
        bool draw = _renderFps <= 0 || now >= _drawDue;
        if (draw)
        {
            _drawDue = _renderFps <= 0 ? now : Math.Max(_drawDue + (long)(Stopwatch.Frequency / _renderFps), now);
            _drawn++;
        }
        _frames++;
        if (RenderingServer.RenderLoopEnabled != draw)
            RenderingServer.RenderLoopEnabled = draw;
        (_frameAt, _frameDrawn) = (now, draw);
        if (now - _countedFrom < Stopwatch.Frequency)
            return;
        // Once a second: what the frames came to (the "perf" action reads it).
        double seconds = (now - _countedFrom) / (double)Stopwatch.Frequency;
        var pause = GC.GetTotalPauseDuration();
        _perf["frames_per_second"] = Math.Round(_frames / seconds, 1);
        _perf["drawn_per_second"] = Math.Round(_drawn / seconds, 1);
        _perf["render_fps"] = _renderFps;
        _perf["time_scale"] = Engine.TimeScale;
        _perf["drawn_ms"] = Math.Round(_drawnTicks * ms / Math.Max(1, _drawn), 2);                                    // a frame that was drawn
        _perf["skipped_ms"] = Math.Round((now - _countedFrom - _drawnTicks) * ms / Math.Max(1, _frames - _drawn), 2); // ... and one only processed
        _perf["worst_ms"] = Math.Round(_worstTicks * ms, 1);
        _perf["slow_frames_per_second"] = Math.Round(_slow / seconds, 1);     // frames of SlowFrameMs or more
        _perf["slow_ms_per_second"] = Math.Round(_slowTicks * ms / seconds, 1);
        _perf["jobs_ms_per_second"] = Math.Round(_jobTicksSum * ms / seconds, 1);
        _perf["caught_exceptions"] = CaughtExceptions; // since the game started (McpMod.CrashGuards.cs)
        _perf["gc_ms_per_second"] = Math.Round((pause - _gcPause).TotalMilliseconds / seconds, 1);
        (_drawn, _frames, _slow, _drawnTicks, _worstTicks, _slowTicks, _jobTicksSum, _gcPause, _countedFrom) = (0, 0, 0, 0, 0, 0, 0, pause, now);
    }

    // The game runs a full, blocking garbage collection every time a room's assets load
    // (PreloadManager.LoadRoomAssets; also LoadActAssets and LoadRunAssets). At its own speed that is one
    // every half minute, behind the room's fade. At a fast clock it is one or two a second, 50-140 ms
    // each with nothing processed or drawn: the longest frames there were (2026-12-01). Here such a
    // collection runs at most once in ForcedGcSeconds; the runtime's own collections go on as ever.
    private const double ForcedGcSeconds = 30.0;
    private static long _lastForcedGc;

    public static void CollectSometimes()
    {
        long now = Stopwatch.GetTimestamp();
        if (_lastForcedGc != 0 && now - _lastForcedGc < ForcedGcSeconds * Stopwatch.Frequency)
            return;
        _lastForcedGc = now;
        GC.Collect();
    }

    private static IEnumerable<CodeInstruction> SpaceOutCollections(IEnumerable<CodeInstruction> instructions)
    {
        var collect = AccessTools.Method(typeof(GC), nameof(GC.Collect), Type.EmptyTypes);
        var spaced = AccessTools.Method(typeof(McpMod), nameof(CollectSometimes));
        foreach (var instruction in instructions)
        {
            if (instruction.Calls(collect))
                instruction.operand = spaced;
            yield return instruction;
        }
    }

    private static void TryApplyPacePatches()
    {
        int spaced = 0;
        try
        {
            var harmony = new Harmony("com.sts2mcp.pace");
            var type = AccessTools.TypeByName("MegaCrit.Sts2.Core.Assets.PreloadManager");
            var loaders = type == null
                ? new List<System.Reflection.MethodInfo>()
                : AccessTools.GetDeclaredMethods(type).Where(m => m.Name is "LoadRoomAssets" or "LoadActAssets" or "LoadRunAssets").ToList();
            foreach (var loader in loaders)
            {
                var body = AccessTools.AsyncMoveNext(loader);
                if (body == null)
                    continue;
                harmony.Patch(body, transpiler: new HarmonyMethod(typeof(McpMod), nameof(SpaceOutCollections)));
                spaced++;
            }
        }
        catch (Exception ex)
        {
            GD.Print($"[STS2 MCP] Pace: {ex.GetType().Name}: {ex.Message}");
        }
        GD.Print($"[STS2 MCP] Pace: forced collections spaced out in {spaced} asset loaders");
    }
}
