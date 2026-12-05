using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Reflection;
using System.Text.Json;
using Godot;
using MegaCrit.Sts2.Core.Context;
using MegaCrit.Sts2.Core.Entities.Cards;
using MegaCrit.Sts2.Core.Entities.Creatures;
using MegaCrit.Sts2.Core.Entities.Players;
using MegaCrit.Sts2.Core.Map;
using MegaCrit.Sts2.Core.Models.Events;
using MegaCrit.Sts2.Core.Nodes.Cards;
using MegaCrit.Sts2.Core.Nodes.Cards.Holders;
using MegaCrit.Sts2.Core.Nodes.Combat;
using MegaCrit.Sts2.Core.Nodes.CommonUi;
using MegaCrit.Sts2.Core.Nodes.Events;
using MegaCrit.Sts2.Core.Nodes.Events.Custom;
using MegaCrit.Sts2.Core.Nodes.Events.Custom.CrystalSphere;
using MegaCrit.Sts2.Core.Nodes.GodotExtensions;
using MegaCrit.Sts2.Core.Nodes.Potions;
using MegaCrit.Sts2.Core.Nodes.Relics;
using MegaCrit.Sts2.Core.Nodes.RestSite;
using MegaCrit.Sts2.Core.Nodes.Rewards;
using MegaCrit.Sts2.Core.Nodes.Rooms;
using MegaCrit.Sts2.Core.Nodes.Screens;
using MegaCrit.Sts2.Core.Nodes.Screens.CardSelection;
using MegaCrit.Sts2.Core.Nodes.Screens.CharacterSelect;
using MegaCrit.Sts2.Core.Nodes.Screens.GameOverScreen;
using MegaCrit.Sts2.Core.Nodes.Screens.MainMenu;
using MegaCrit.Sts2.Core.Nodes.Screens.Map;
using MegaCrit.Sts2.Core.Nodes.Screens.Overlays;
using MegaCrit.Sts2.Core.Nodes.Screens.Shops;
using MegaCrit.Sts2.Core.Nodes.Screens.TreasureRoomRelic;
using MegaCrit.Sts2.Core.Rooms;
using MegaCrit.Sts2.Core.Runs;

namespace STS2_MCP;

// sts2bot: where the pointer (McpMod.Mouse.cs) goes for each action. What is found here is found as the action itself
// finds it (McpMod.Actions.cs); an action whose target is not found is simply done without a gesture.
public static partial class McpMod
{
    private static Vector2? PointOf(Control? control) =>
        control != null && GodotObject.IsInstanceValid(control) && control.IsVisibleInTree()
            ? control.GetGlobalTransformWithCanvas() * (control.Size * 0.5f)
            : null;

    private static Func<Vector2?> At(Control? control) => () => PointOf(control);

    private static Func<Vector2?> Found(Func<Control?> find) => () => PointOf(find());

    // A place on the screen, as fractions of it (not quite the same one twice).
    private static Func<Vector2?> Spot(float x, float y)
    {
        var place = PointerRoot().GetVisibleRect().Size * new Vector2(x, y)
            + new Vector2(_pointerRandom.Next(-40, 41), _pointerRandom.Next(-25, 26));
        return () => place;
    }

    private static Gesture? Clicking(Control? target) => PointOf(target) == null ? null : new Gesture().Click(At(target));

    private static T? Nth<T>(IReadOnlyList<T> list, int i) where T : class => i >= 0 && i < list.Count ? list[i] : null;

    private static Gesture? GestureFor(string action, Dictionary<string, JsonElement> data)
    {
        int Number(string key) => data.TryGetValue(key, out var e) && e.ValueKind == JsonValueKind.Number && e.TryGetInt32(out var v) ? v : 0;
        string Text(string key) => data.TryGetValue(key, out var e) ? e.ToString() : "";

        var root = PointerRoot();
        if (action == "menu_select")
            return MenuGesture(root, Text("option").Trim());
        if (!RunManager.Instance.IsInProgress)
            return null;
        var player = LocalContext.GetMe(RunManager.Instance.DebugOnlyGetState()!);
        if (player == null)
            return null;
        var overlay = NOverlayStack.Instance?.Peek();

        switch (action)
        {
            case "play_card":
                return PlayCardGesture(player, Number("card_index"), Text("target"));
            case "use_potion":
                return PotionGesture(player, Number("slot"), Text("target"), use: true);
            case "discard_potion":
                return PotionGesture(player, Number("slot"), "", use: false);
            case "end_turn":
                return NCombatRoom.Instance is { } combat ? Clicking(FindFirst<NEndTurnButton>(combat)) : null;
            case "choose_map_node":
            {
                var map = NMapScreen.Instance;
                if (map == null)
                    return null;
                var open = FindAll<NMapPoint>(map)
                    .Where(p => p.State == MapPointState.Travelable && p.Point != null)
                    .OrderBy(p => p.Point!.coord.col)
                    .ToList();
                return Clicking(Nth(open, Number("index")));
            }
            case "choose_event_option":
                return NEventRoom.Instance is { } events ? Clicking(Nth(FindAll<NEventOptionButton>(events), Number("index"))) : null;
            case "advance_dialogue":
                return NEventRoom.Instance is { } talk
                    ? Clicking(FindFirst<NAncientEventLayout>(talk)?.GetNodeOrNull<NClickableControl>("%DialogueHitbox"))
                    : null;
            case "choose_rest_option":
                return NRestSiteRoom.Instance is { } rest ? Clicking(Nth(FindAll<NRestSiteButton>(rest), Number("index"))) : null;
            case "shop_purchase":
                return PurchaseGesture(player, Number("index"));
            case "claim_reward":
                return overlay is NRewardsScreen rewards
                    ? Clicking(Nth(FindAll<NRewardButton>(rewards).Where(b => b.IsEnabled && b.Reward != null).ToList(), Number("index")))
                    : null;
            case "select_card_reward":
                return overlay is NCardRewardSelectionScreen picks
                    ? Clicking(Nth(FindAllSortedByPosition<NCardHolder>(picks), Number("card_index"))?.Hitbox)
                    : null;
            case "skip_card_reward":
                return overlay is NCardRewardSelectionScreen skips
                    ? Clicking(FindAll<NCardRewardAlternativeButton>(skips).FirstOrDefault())
                    : null;
            case "proceed":
                return ProceedGesture(root);
            case "select_card":
                return overlay is NCardGridSelectionScreen or NChooseACardSelectionScreen
                    ? Clicking(Nth(FindAllSortedByPosition<NGridCardHolder>((Node)overlay), Number("index"))?.Hitbox)
                    : null;
            case "confirm_selection":
                return overlay is NCardGridSelectionScreen confirm
                    ? Clicking(FindAll<NConfirmButton>(confirm).FirstOrDefault(b => b.IsEnabled && b.IsVisibleInTree()))
                    : null;
            case "cancel_selection":
                if (overlay is NChooseACardSelectionScreen choose)
                    return Clicking(choose.GetNodeOrNull<NClickableControl>("SkipButton"));
                return overlay is NCardGridSelectionScreen cancel
                    ? Clicking(FindAll<NBackButton>(cancel).LastOrDefault(b => b.IsEnabled && b.IsVisibleInTree()))
                    : null;
            case "select_bundle":
                return overlay is NChooseABundleSelectionScreen bundles
                    ? Clicking(Nth(FindAll<NCardBundle>(bundles), Number("index"))?.Hitbox)
                    : null;
            case "confirm_bundle_selection":
                return overlay is NChooseABundleSelectionScreen taken ? Clicking(taken.GetNodeOrNull<NConfirmButton>("%Confirm")) : null;
            case "cancel_bundle_selection":
                return overlay is NChooseABundleSelectionScreen left ? Clicking(left.GetNodeOrNull<NBackButton>("%Cancel")) : null;
            case "combat_select_card":
                return NPlayerHand.Instance is { } held ? Clicking(Nth(held.ActiveHolders, Number("card_index"))?.Hitbox) : null;
            case "combat_confirm_selection":
                return Clicking(NPlayerHand.Instance?.GetNodeOrNull<NConfirmButton>("%SelectModeConfirmButton"));
            case "select_relic":
                return overlay is NChooseARelicSelection relics ? Clicking(Nth(FindAll<NRelicBasicHolder>(relics), Number("index"))) : null;
            case "skip_relic_selection":
                return overlay is NChooseARelicSelection none ? Clicking(none.GetNodeOrNull<NClickableControl>("SkipButton")) : null;
            case "claim_treasure_relic":
            {
                var chest = FindFirst<NTreasureRoom>(root)?.GetNodeOrNull<NTreasureRoomRelicCollection>("%RelicCollection");
                if (chest == null)
                    return null;
                var shown = FindAll<NTreasureRoomRelicHolder>(chest).Where(h => h.IsEnabled && h.IsVisibleInTree() && h.Relic?.Model != null).ToList();
                return Clicking(Nth(shown, Number("index")));
            }
            case "crystal_sphere_set_tool":
                return overlay is NCrystalSphereScreen tools
                    ? Clicking(tools.GetNodeOrNull<NClickableControl>(Text("tool") == "big" ? "%BigDivinationButton" : "%SmallDivinationButton"))
                    : null;
            case "crystal_sphere_click_cell":
                return overlay is NCrystalSphereScreen cells
                    ? Clicking(FindAll<NCrystalSphereCell>(cells).FirstOrDefault(c => c.Entity.X == Number("x") && c.Entity.Y == Number("y")))
                    : null;
            case "crystal_sphere_proceed":
                return overlay is NCrystalSphereScreen sphere ? Clicking(FindCrystalSphereProceedButton(sphere)) : null;
            default:
                return null;
        }
    }

    // A card is picked up and dragged: onto the enemy it is aimed at (with the game's targeting arrow), or up onto the field.
    private static Gesture? PlayCardGesture(Player player, int index, string targetId)
    {
        var hand = player.PlayerCombatState?.Hand;
        var ui = NPlayerHand.Instance;
        if (hand == null || ui == null || index < 0 || index >= hand.Cards.Count)
            return null;
        var card = hand.Cards[index];
        var holder = ui.ActiveHolders.FirstOrDefault(h => h.CardModel == card);
        if (holder == null)
            return null;
        var enemy = card.TargetType == TargetType.AnyEnemy ? EnemyNode(player, targetId) : null;

        var gesture = new Gesture().Move(At(holder.Hitbox)).Pause(0.14).Press().Do(() => holder.BeginDrag());
        Action<Vector2> carry = place => CarryCard(holder, place);
        if (enemy == null)
        {
            gesture.Move(Spot(0.5f, 0.48f), carry).Pause(0.12, carry).Release();
        }
        else
        {
            gesture.Move(Spot(0.5f, 0.62f), carry)
                .Do(() =>
                {
                    var view = PointerRoot().GetVisibleRect().Size;
                    CarryCard(holder, new Vector2(view.X * 0.5f, view.Y - holder.Hitbox.Size.Y * 0.375f));
                    holder.SetTargetScale(Vector2.One * 0.75f);
                    AimFrom((Control?)holder.CardNode ?? holder);
                })
                .Move(At(enemy.Hitbox), AimAt)
                .Do(() => Mark(enemy))
                .Pause(0.18, AimAt)
                .Release()
                .Do(() => StopAiming(enemy));
        }
        // Should the card still be in the hand a moment after it was to be played, it goes back to its place.
        return gesture.Do(() => _pointerLater.Add((Stopwatch.GetTimestamp() + Stopwatch.Frequency / 2, () =>
        {
            if (!GodotObject.IsInstanceValid(holder) || NPlayerHand.Instance?.ActiveHolders.Contains(holder) != true || holder.CardModel != card)
                return;
            holder.CancelDrag();
            holder.SetDefaultTargets();
        })));
    }

    private static void CarryCard(NHandCardHolder holder, Vector2 place)
    {
        if (GodotObject.IsInstanceValid(holder) && holder.GetParent() is CanvasItem parent)
            holder.SetTargetPosition(parent.GetGlobalTransformWithCanvas().AffineInverse() * place);
    }

    private static NCreature? EnemyNode(Player player, string targetId)
    {
        if (player.Creature.CombatState is not { } combat)
            return null;
        var target = ResolveTarget(combat, targetId);
        return target == null ? null : NCombatRoom.Instance?.GetCreatureNode(target);
    }

    private static NTargetingArrow? TargetingArrow()
    {
        if (!RunManager.Instance.IsInProgress || NCombatRoom.Instance == null)
            return null;
        return GetInstanceFieldValue(NTargetManager.Instance, "_targetingArrow") as NTargetingArrow;
    }

    // The game's own arrow, driven by us (asked as for a controller, it does not follow the real mouse).
    private static void AimFrom(Control from) => TargetingArrow()?.StartDrawingFrom(from, true);

    private static void AimAt(Vector2 place)
    {
        var arrow = TargetingArrow();
        if (arrow == null)
            return;
        // (without this it eases after the pointer, and at a fast clock overshoots)
        typeof(NTargetingArrow).GetField("_currentArrowPos", BindingFlags.Instance | BindingFlags.NonPublic)?.SetValue(arrow, null);
        arrow.UpdateDrawingTo(place);
    }

    private static void Mark(NCreature enemy)
    {
        if (!GodotObject.IsInstanceValid(enemy))
            return;
        TargetingArrow()?.SetHighlightingOn(true);
        enemy.ShowSingleSelectReticle();
    }

    private static void StopAiming(NCreature? enemy)
    {
        var arrow = TargetingArrow();
        if (arrow != null && arrow.Visible && NTargetManager.Instance.IsInSelection == false)
            arrow.StopDrawing();
        if (enemy != null && GodotObject.IsInstanceValid(enemy))
            enemy.HideSingleSelectReticle();
    }

    // The potion is clicked, then (to drink or throw it) whom it is for.
    private static Gesture? PotionGesture(Player player, int slot, string targetId, bool use)
    {
        var belt = FindFirst<NPotionContainer>(PointerRoot());
        var holders = belt == null ? null : GetInstanceFieldValue(belt, "_potionHolders") as System.Collections.IList;
        if (holders == null || slot < 0 || slot >= holders.Count || holders[slot] is not Control holder)
            return null;
        var gesture = new Gesture().Click(At(holder));
        var potion = player.GetPotionAtSlotIndex(slot);
        if (!use || potion == null)
            return gesture;
        if (potion.TargetType == TargetType.AnyEnemy && EnemyNode(player, targetId) is { } enemy)
        {
            return gesture.Do(() => AimFrom(holder))
                .Move(At(enemy.Hitbox), AimAt)
                .Do(() => Mark(enemy))
                .Pause(0.15, AimAt)
                .Press()
                .Release()
                .Do(() => StopAiming(enemy));
        }
        var self = NCombatRoom.Instance?.GetCreatureNode(player.Creature);
        return self == null ? gesture : gesture.Click(At(self.Hitbox));
    }

    private static Gesture? PurchaseGesture(Player player, int index)
    {
        if (player.RunState.CurrentRoom is MerchantRoom && NMerchantRoom.Instance is { } shop)
        {
            var inventory = shop.Inventory?.Inventory ?? RunManager.Instance.MerchantSynchronizer?.GetLocalInventory();
            var entry = inventory == null ? null : Nth(inventory.AllEntries.ToList(), index);
            if (entry == null)
                return null;
            var gesture = new Gesture();
            // (not if the pointer is already on its way to open the shelf for the state read: ClickShown)
            if (shop.Inventory is { IsOpen: false } && !PointerBusy())
            {
                gesture.Click(At(shop.MerchantButton)).Do(() =>
                {
                    if (shop.Inventory is { IsOpen: false })
                        shop.OpenInventory();
                }).Pause(0.5);
            }
            return gesture.Click(Found(() => FindAll<NMerchantSlot>(shop).FirstOrDefault(s => s.Entry == entry)?.Hitbox));
        }
        if (player.RunState.CurrentRoom is EventRoom room && room.CanonicalEvent is FakeMerchant canonical
            && NEventRoom.Instance is { } events && FindFirst<NFakeMerchant>(events) is { } fake)
        {
            var merchant = (room.LocalMutableEvent ?? canonical) as FakeMerchant ?? canonical;
            var entry = Nth(merchant.Inventory.AllEntries.ToList(), index);
            return entry == null
                ? null
                : new Gesture().Click(Found(() => FindAll<NMerchantSlot>(fake).FirstOrDefault(s => s.Entry == entry)?.Hitbox));
        }
        return null;
    }

    private static Gesture? ProceedGesture(Node root)
    {
        if (NOverlayStack.Instance?.Peek() is NRewardsScreen rewards && FindFirst<NProceedButton>(rewards) is { IsEnabled: true } done)
            return Clicking(done);
        if (NRestSiteRoom.Instance is { } rest && rest.ProceedButton.IsEnabled)
            return Clicking(rest.ProceedButton);
        if (NMerchantRoom.Instance is { } shop)
        {
            // The shop's shelf is closed first, as a person would (the action then finds it closed and goes on).
            var gesture = new Gesture();
            if (shop.Inventory?.IsOpen == true && FindFirst<NBackButton>(shop) is { IsEnabled: true } back)
                gesture.Click(At(back)).Do(() => back.ForceClick()).Pause(0.35);
            return gesture.Click(At(shop.ProceedButton));
        }
        if (NEventRoom.Instance is { } events && FindFirst<NFakeMerchant>(events) is { } fake)
        {
            var gesture = new Gesture();
            if (FindFirst<NMerchantInventory>(fake) is { IsOpen: true } && FindFirst<NBackButton>(fake) is { IsEnabled: true } back)
                gesture.Click(At(back)).Do(() => back.ForceClick()).Pause(0.35);
            return gesture.Click(Found(() => FindFirst<NProceedButton>(fake)));
        }
        return Clicking(FindFirst<NTreasureRoom>(root)?.ProceedButton);
    }

    private static Gesture? MenuGesture(Node root, string option)
    {
        string wanted = option.ToLowerInvariant();
        Gesture? Field(object owner, string name) => Clicking(GetInstanceFieldValue(owner, name) as Control);

        var over = NOverlayStack.Instance?.Peek() as NGameOverScreen ?? FindAll<NGameOverScreen>(root).FirstOrDefault(IsNodeVisible);
        if (over != null)
            return Field(over, wanted == "continue" ? "_continueButton" : "_mainMenuButton");

        var popup = FindVisibleVerticalPopup(root);
        var choices = popup != null ? GetPopupOptions(popup) : GetVisiblePopupButtonOptions(root);
        var chosen = choices.FirstOrDefault(c => string.Equals(c.Name, option, StringComparison.OrdinalIgnoreCase));
        if (chosen.Button != null)
            return Clicking(chosen.Button);
        if (FindVisibleGenericFtue(root) is { } tutorial)
            return Clicking(FindFtueAdvanceButton(tutorial));
        if (wanted == "confirm" && FindModeDisclaimerConfirm(root) is { } disclaimer)
            return Clicking(disclaimer);

        if (FindModeScreen(root) is { } select)
        {
            if (wanted == "back")
                return Field(select, "_backButton");
            if (wanted is "confirm" or "embark")
                return Field(select, "_embarkButton");
            return Clicking(FindAll<NCharacterSelectButton>(select)
                .FirstOrDefault(b => string.Equals(b.Character?.Id.Entry, option, StringComparison.OrdinalIgnoreCase)));
        }

        if (FindFirst<NMainMenu>(root) is not { } menu)
            return null;
        if (FindFirst<NSingleplayerSubmenu>(root) is { } modes && IsNodeVisible(modes))
            return Field(modes, wanted == "back" ? "_backButton" : $"_{wanted}Button");
        return Field(menu, wanted == "abandon_run" ? "_abandonRunButton" : $"_{wanted}Button");
    }
}
