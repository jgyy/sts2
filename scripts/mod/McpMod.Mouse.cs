using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Net;
using System.Text.Json;
using System.Threading.Tasks;
using Godot;
using MegaCrit.Sts2.Core.Nodes;

namespace STS2_MCP;

// sts2bot: a mouse pointer of the bot's own (--mouse), so that watching it play looks like a person playing.
// Before an action is carried out the pointer goes to what it acts on, clicking or dragging (where to is in
// McpMod.MouseTargets.cs), and the request is answered once it is there. The pointer is drawn with the game's own
// cursor images; the real mouse is not moved. The game is told where it is, so that things light up under it, but it
// is never given a click: it is the action that acts.
public static partial class McpMod
{
    private const double PointerIdleSeconds = 15.0; // without a gesture this long, the real mouse is shown again
    private static bool _pointerOn, _pointerHooked, _pointerShown, _pointerDown, _pointerMissed;
    private static Vector2 _pointer = new(960, 760), _pointerSent = new(-1, -1), _pointerFrom, _pointerBend;
    private static readonly Queue<PointerStep> _pointerSteps = new();
    private static PointerStep? _step;
    private static long _stepAt, _gestureAt, _ringAt;
    private static double _stepSeconds;
    private static Vector2 _ringPlace;
    private static CanvasLayer? _pointerLayer;
    private static Sprite2D? _pointerSprite, _ringSprite;
    private static Texture2D? _cursorUp, _cursorTilted;
    private static readonly List<(long Due, Action Do)> _pointerLater = new();
    private static readonly Random _pointerRandom = new();
    private static readonly Vector2 CursorHotspot = new(14, 5); // NCursorManager's own

    // One thing the pointer does: go somewhere (To) or stay for a while.
    private sealed class PointerStep
    {
        public double Seconds;
        public Func<Vector2?>? To;
        public Action? Start;
        public Action<Vector2>? Each; // each frame, with where the pointer is (a card carried, an arrow aimed)
        public TaskCompletionSource<bool>? Done;
    }

    // What one action looks like.
    private sealed class Gesture
    {
        public readonly List<PointerStep> Steps = new();

        private Gesture Add(PointerStep step)
        {
            Steps.Add(step);
            return this;
        }

        public Gesture Move(Func<Vector2?> to, Action<Vector2>? each = null) => Add(new PointerStep { To = to, Each = each });
        public Gesture Pause(double seconds, Action<Vector2>? each = null) => Add(new PointerStep { Seconds = seconds, Each = each });
        public Gesture Do(Action what) => Add(new PointerStep { Start = what });
        public Gesture Press() => Do(() => _pointerDown = true).Pause(0.07);
        public Gesture Release() => Do(ShowClick).Pause(0.06);
        public Gesture Click(Func<Vector2?> to) => Move(to).Pause(0.09).Press().Release();
    }

    private static double SecondsSince(long then) => (Stopwatch.GetTimestamp() - then) / (double)Stopwatch.Frequency;

    private static Window PointerRoot() => ((SceneTree)Engine.GetMainLoop()).Root;

    private static bool PointerBusy() => _step != null || _pointerSteps.Count > 0;

    private static bool TryHandleMouseAction(string action, Dictionary<string, JsonElement> parsed, HttpListenerResponse response)
    {
        if (action == "set_mouse")
        {
            bool on = parsed.TryGetValue("on", out var elem) && elem.ValueKind == JsonValueKind.True;
            var set = RunOnMainThread(() =>
            {
                EnablePointer(on);
                return new Dictionary<string, object?> { ["status"] = "ok", ["message"] = on ? "Mouse pointer on" : "Mouse pointer off" };
            });
            SendJson(response, set.GetAwaiter().GetResult());
            return true;
        }
        if (_pointerOn)
        {
            // Show the action before it is done: the action, and the answer, wait for the pointer.
            try
            {
                var shown = RunOnMainThread(() =>
                {
                    var gesture = GestureFor(action, parsed);
                    return gesture == null ? Task.CompletedTask : PlayGesture(gesture);
                }).GetAwaiter().GetResult();
                if (!shown.Wait(TimeSpan.FromSeconds(5)))
                    GD.Print($"[STS2 MCP] Pointer: gave up waiting for {action}");
            }
            catch (Exception ex)
            {
                GD.Print($"[STS2 MCP] Pointer: {action}: {ex.GetType().Name}: {ex.Message}");
            }
        }
        return false;
    }

    private static void EnablePointer(bool on)
    {
        _pointerOn = on;
        if (on && !_pointerHooked)
        {
            ((SceneTree)Engine.GetMainLoop()).Connect(SceneTree.SignalName.ProcessFrame, Callable.From(PointerFrame));
            _pointerHooked = true;
        }
        if (!on)
        {
            DropGestures();
            ShowPointer(false);
        }
    }

    private static Task PlayGesture(Gesture gesture)
    {
        if (gesture.Steps.Count == 0)
            return Task.CompletedTask;
        var done = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        gesture.Steps[^1].Done = done;
        if (!PointerBusy())
        {
            // (the viewport only follows the pointer while it believes there is a mouse over it)
            PointerRoot().Notification((int)Node.NotificationVpMouseEnter);
        }
        foreach (var step in gesture.Steps)
            _pointerSteps.Enqueue(step);
        _gestureAt = Stopwatch.GetTimestamp();
        return done.Task;
    }

    // The state builder's own clicks (the chest, the merchant): shown first when the pointer is on.
    private static void ClickShown(Control target, Action click)
    {
        if (!_pointerOn)
        {
            click();
            return;
        }
        if (PointerBusy())
            return; // (the next state read asks again)
        PlayGesture(new Gesture().Pause(0.4).Click(At(target)).Do(() =>
        {
            if (GodotObject.IsInstanceValid(target))
                click();
        }));
    }

    private static void ShowClick()
    {
        _pointerDown = false;
        if (_pointerMissed)
            return;
        _ringAt = Stopwatch.GetTimestamp();
        _ringPlace = _pointer;
    }

    private static void DropGestures()
    {
        _step?.Done?.TrySetResult(false);
        foreach (var step in _pointerSteps)
            step.Done?.TrySetResult(false);
        _step = null;
        _pointerSteps.Clear();
        _pointerDown = false;
        StopAiming(null);
    }

    private static void PointerFrame()
    {
        if (!_pointerOn)
            return;
        try
        {
            for (int i = _pointerLater.Count - 1; i >= 0; i--)
            {
                if (Stopwatch.GetTimestamp() < _pointerLater[i].Due)
                    continue;
                var later = _pointerLater[i].Do;
                _pointerLater.RemoveAt(i);
                later();
            }
            if (!PointerBusy() && (_gestureAt == 0 || SecondsSince(_gestureAt) > PointerIdleSeconds))
            {
                ShowPointer(false);
                return;
            }
            AdvanceGesture();
            ShowPointer(true);
        }
        catch (Exception ex)
        {
            GD.Print($"[STS2 MCP] Pointer: {ex.GetType().Name}: {ex.Message}");
            DropGestures();
        }
    }

    // The way to a target: faster in the middle than at its ends, along a slight curve, like a hand's. In real time,
    // whatever the game's clock does.
    private static void AdvanceGesture()
    {
        if (_step == null)
        {
            if (!_pointerSteps.TryDequeue(out _step))
                return;
            _stepAt = Stopwatch.GetTimestamp();
            _stepSeconds = _step.Seconds;
            _step.Start?.Invoke();
            if (_step.To != null)
            {
                var first = _step.To();
                _pointerMissed = first == null;
                if (first is { } target)
                {
                    _pointerFrom = _pointer;
                    var way = target - _pointer;
                    _stepSeconds = (0.11 + 0.28 * Math.Min(1.0, way.Length() / 1400.0)) * (0.85 + 0.3 * _pointerRandom.NextDouble());
                    _pointerBend = new Vector2(-way.Y, way.X) * (float)((_pointerRandom.NextDouble() - 0.5) * 0.22);
                }
            }
        }
        float done = _stepSeconds <= 0 ? 1.0f : (float)Math.Min(1.0, SecondsSince(_stepAt) / _stepSeconds);
        if (_step.To?.Invoke() is { } to) // (asked each frame: a card rising under the pointer moves)
        {
            var view = PointerRoot().GetVisibleRect().Size;
            to = to.Clamp(new Vector2(2, 2), view - new Vector2(2, 2));
            float eased = done * done * done * (done * (done * 6f - 15f) + 10f);
            _pointer = _pointerFrom.Lerp(to, eased) + _pointerBend * (2f * eased * (1f - eased));
        }
        _step.Each?.Invoke(_pointer);
        if (done >= 1.0f)
        {
            _step.Done?.TrySetResult(true);
            _step = null;
        }
    }

    private static void ShowPointer(bool show)
    {
        if (!show)
        {
            if (!_pointerShown)
                return;
            _pointerShown = false;
            if (_pointerLayer != null && GodotObject.IsInstanceValid(_pointerLayer))
                _pointerLayer.Visible = false;
            Input.MouseMode = Input.MouseModeEnum.Visible;
            return;
        }
        var root = PointerRoot();
        if (_pointerLayer == null || !GodotObject.IsInstanceValid(_pointerLayer))
        {
            _pointerLayer = new CanvasLayer { Layer = 1000, Name = "Sts2botPointer" };
            _pointerSprite = new Sprite2D { Centered = false };
            _ringSprite = new Sprite2D { Texture = RingTexture(), Visible = false };
            _pointerLayer.AddChild(_ringSprite);
            _pointerLayer.AddChild(_pointerSprite);
            root.AddChild(_pointerLayer);
        }
        _pointerShown = true;
        _pointerLayer.Visible = true;
        if (Input.MouseMode != Input.MouseModeEnum.Hidden)
            Input.MouseMode = Input.MouseModeEnum.Hidden; // (one pointer on the screen, not two)

        var manager = NGame.Instance?.CursorManager;
        if (manager != null)
        {
            if (_cursorUp == null && GetInstanceFieldValue(manager, "_cursorNotTilted") is Image up)
                _cursorUp = ImageTexture.CreateFromImage(up);
            if (_cursorTilted == null && GetInstanceFieldValue(manager, "_cursorTilted") is Image tilted)
                _cursorTilted = ImageTexture.CreateFromImage(tilted);
        }
        var stretch = root.GetFinalTransform().Scale; // (the cursor at its own size on the screen, as the system's is)
        _pointerSprite!.Texture = _pointerDown ? _cursorTilted ?? _cursorUp : _cursorUp;
        _pointerSprite.Scale = Vector2.One / stretch;
        _pointerSprite.Position = _pointer - CursorHotspot / stretch;

        float age = _ringAt == 0 ? 1f : (float)(SecondsSince(_ringAt) / 0.35);
        _ringSprite!.Visible = age < 1f;
        if (age < 1f)
        {
            _ringSprite.Position = _ringPlace;
            _ringSprite.Scale = Vector2.One * (0.4f + 0.9f * age);
            _ringSprite.Modulate = new Color(1f, 0.88f, 0.45f, 0.9f * (1f - age));
        }

        if (_pointer.DistanceSquaredTo(_pointerSent) > 0.25f)
        {
            var motion = new InputEventMouseMotion { Position = _pointer, GlobalPosition = _pointer, Relative = _pointer - _pointerSent };
            _pointerSent = _pointer;
            root.PushInput(motion, true);
        }
    }

    private static Texture2D RingTexture()
    {
        var image = Image.CreateEmpty(64, 64, false, Image.Format.Rgba8);
        for (int y = 0; y < 64; y++)
        for (int x = 0; x < 64; x++)
        {
            float off = Math.Abs(new Vector2(x - 31.5f, y - 31.5f).Length() - 27f);
            image.SetPixel(x, y, new Color(1f, 1f, 1f, Math.Clamp(1f - off / 3.5f, 0f, 1f)));
        }
        return ImageTexture.CreateFromImage(image);
    }
}
