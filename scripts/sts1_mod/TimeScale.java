package sts2botspeed;

import com.badlogic.gdx.Gdx;
import com.badlogic.gdx.backends.lwjgl.LwjglApplicationConfiguration;
import com.badlogic.gdx.backends.lwjgl.LwjglGraphics;
import com.badlogic.gdx.math.MathUtils;
import com.evacipated.cardcrawl.modthespire.lib.SpireInitializer;
import com.evacipated.cardcrawl.modthespire.lib.SpirePatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePostfixPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePrefixPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpireReturn;
import com.megacrit.cardcrawl.cards.AbstractCard;
import com.megacrit.cardcrawl.characters.AbstractPlayer;
import com.megacrit.cardcrawl.core.AbstractCreature;
import com.megacrit.cardcrawl.core.CardCrawlGame;
import com.megacrit.cardcrawl.core.Settings;
import com.megacrit.cardcrawl.dungeons.AbstractDungeon;
import com.megacrit.cardcrawl.events.shrines.GremlinMatchGame;
import com.megacrit.cardcrawl.map.MapRoomNode;
import com.megacrit.cardcrawl.monsters.AbstractMonster;
import com.megacrit.cardcrawl.monsters.MonsterGroup;
import com.megacrit.cardcrawl.powers.AbstractPower;
import com.megacrit.cardcrawl.rooms.AbstractRoom;
import com.megacrit.cardcrawl.screens.CardRewardScreen;
import com.megacrit.cardcrawl.screens.DeathScreen;
import com.megacrit.cardcrawl.screens.GameOverScreen;
import com.megacrit.cardcrawl.screens.VictoryScreen;
import com.megacrit.cardcrawl.unlock.UnlockTracker;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import org.lwjgl.opengl.Display;

@SpireInitializer
public class TimeScale {
    public static float factor = 1.0f;
    // The game's logic was written for frames of a few hundredths of a second: its lerps (MathHelper's, at 6-20 times the
    // frame time) overshoot past 1/6 s and run away past 1/3 s, and CardCrawlGame.render skips any frame whose raw time is
    // over 0.1 s. So the raw time is left alone, and a frame's update runs as several steps of at most MAX_STEP (the step
    // x16 at 240 fps took) of the faster clock: at x60 and 165 fps, six steps of 0.06 s.
    static final float MAX_STEP = 1.0f / 15.0f;
    static final int MAX_STEPS = 12; // (more would let a slow frame make the next slower still)
    static float step = -1.0f; // the game time of the step being run, -1 outside them
    static boolean capped = false;
    // What the last PERF_EVERY seconds took, printed to the game's log.
    static final float PERF_EVERY = 60.0f;
    static float perfTime = 0.0f;
    static int perfFrames = 0, perfSteps = 0;
    static long perfUpdateNs = 0, perfWorstNs = 0;

    public static void initialize() {
        String raw = System.getenv("STS2BOT_TIME_SCALE");
        if (raw != null) {
            try {
                factor = Math.max(1.0f, Math.min(100.0f, Float.parseFloat(raw.trim())));
            } catch (NumberFormatException e) {
                factor = 1.0f;
            }
        }
        System.out.println("sts2botspeed: game clock x" + factor);
    }

    @SpirePatch(clz = LwjglGraphics.class, method = "getDeltaTime")
    public static class Delta {
        @SpirePostfixPatch
        public static float Postfix(float __result, LwjglGraphics __instance) {
            return step >= 0.0f ? step : __result * factor;
        }
    }

    @SpirePatch(clz = CardCrawlGame.class, method = "update")
    public static class Steps {
        @SpirePrefixPatch
        public static SpireReturn<Void> Prefix(CardCrawlGame __instance) {
            if (step >= 0.0f) {
                return SpireReturn.Continue();
            }
            if (!capped) {
                capped = true;
                frameCap();
            }
            float raw = Gdx.graphics.getRawDeltaTime();
            float total = raw * factor;
            int n = factor <= 1.0f ? 1 : Math.min(MAX_STEPS, Math.max(1, (int) Math.ceil(total / MAX_STEP)));
            long start = System.nanoTime();
            step = total / n;
            try {
                for (int i = 0; i < n; i++) {
                    __instance.update();
                }
            } finally {
                step = -1.0f;
            }
            perf(raw, n, System.nanoTime() - start);
            return SpireReturn.Return(null);
        }
    }

    static void perf(float raw, int n, long ns) {
        perfTime += raw;
        perfFrames += 1;
        perfSteps += n;
        perfUpdateNs += ns;
        perfWorstNs = Math.max(perfWorstNs, ns);
        if (perfTime >= PERF_EVERY) {
            System.out.println(String.format("sts2botspeed: %.0f frames/s, %.1f steps a frame, update %.2f ms a frame (worst %.1f ms)",
                perfFrames / perfTime, perfSteps / (float) perfFrames, perfUpdateNs / 1e6 / perfFrames, perfWorstNs / 1e6));
            perfTime = 0.0f;
            perfFrames = perfSteps = 0;
            perfUpdateNs = perfWorstNs = 0;
        }
    }

    // Frames drawn a second: STS2BOT_FPS, or (unset, 0 or less) the screen's refresh rate. The game's own choices stop at
    // 240 and are fixed at launch; libGDX reads this every frame.
    static void frameCap() {
        int fps = -1;
        String raw = System.getenv("STS2BOT_FPS");
        if (raw != null) {
            try {
                fps = Integer.parseInt(raw.trim());
            } catch (NumberFormatException e) {
                fps = -1;
            }
        }
        try {
            if (fps <= 0) {
                fps = Display.getDesktopDisplayMode().getFrequency();
            }
            if (fps < 24) {
                System.out.println("sts2botspeed: no frame cap from the screen (" + fps + ")");
                return;
            }
            Field f = LwjglGraphics.class.getDeclaredField("config");
            f.setAccessible(true);
            LwjglApplicationConfiguration config = (LwjglApplicationConfiguration) f.get(Gdx.graphics);
            config.foregroundFPS = fps;
            config.backgroundFPS = fps;
            Settings.MAX_FPS = fps;
            System.out.println("sts2botspeed: " + fps + " frames a second");
        } catch (Exception e) {
            System.out.println("sts2botspeed: frame cap failed: " + e);
        }
    }

    // A lerp never past its target (the safety net for a frame slower than MAX_STEPS steps can cover).
    @SpirePatch(clz = MathUtils.class, method = "lerp", paramtypez = {float.class, float.class, float.class})
    public static class Lerp {
        @SpirePrefixPatch
        public static SpireReturn<Float> Prefix(float fromValue, float toValue, float progress) {
            return progress > 1.0f ? SpireReturn.Return(toValue) : SpireReturn.Continue();
        }
    }

    // The run's clock (Speed Climber: a win in under 20 minutes) in real time: AbstractDungeon.update adds the frame time,
    // which runs `factor` times faster here.
    @SpirePatch(clz = AbstractDungeon.class, method = "update")
    public static class RealPlaytime {
        static boolean counted = false;

        @SpirePrefixPatch
        public static void Prefix(AbstractDungeon __instance) {
            counted = !CardCrawlGame.stopClock;
        }

        @SpirePostfixPatch
        public static void Postfix(AbstractDungeon __instance) {
            if (counted && factor > 1.0f) {
                CardCrawlGame.playtime -= Gdx.graphics.getDeltaTime() * (1.0f - 1.0f / factor);
            }
        }
    }

    @SpirePatch(clz = DeathScreen.class, method = SpirePatch.CONSTRUCTOR, paramtypez = {MonsterGroup.class})
    public static class Unlocks {
        @SpirePostfixPatch
        public static void Postfix(DeathScreen __instance, MonsterGroup m) {
            if (Settings.isDemo || Settings.isDailyRun || Settings.isTrial || Settings.seedSet || AbstractDungeon.player == null) {
                return;
            }
            String key = null;
            if (UnlockTracker.isCharacterLocked("The Silent")) {
                key = "The Silent";
            } else if (UnlockTracker.isCharacterLocked("Defect") && AbstractDungeon.player.chosenClass == AbstractPlayer.PlayerClass.THE_SILENT) {
                key = "Defect";
            } else if (UnlockTracker.isCharacterLocked("Watcher") && !UnlockTracker.isCharacterLocked("Defect")
                    && (UnlockTracker.isAchievementUnlocked("RUBY") || UnlockTracker.isAchievementUnlocked("EMERALD")
                        || UnlockTracker.isAchievementUnlocked("SAPPHIRE") || GameOverScreen.isVictory || everWon())) {
                key = "Watcher";
            }
            if (key != null) {
                UnlockTracker.hardUnlockOverride(key);
                UnlockTracker.lockedCharacters.remove(key);
                System.out.println("sts2botspeed: unlocked " + key);
            }
        }
    }

    // The game's Watcher rule asks for an act 3 achievement (RUBY, EMERALD, SAPPHIRE), and grants none while it is modded
    // (UnlockTracker.unlockAchievement returns at once under Settings.isModded: the first win, 2026-11-24 21:39, left
    // STSAchievements empty and the Watcher locked). A win now, or a CLASS_WIN flag from an earlier one, stands in for it.
    static boolean everWon() {
        return CardCrawlGame.playerPref.getBoolean("IRONCLAD_WIN", false) || CardCrawlGame.playerPref.getBoolean("THE_SILENT_WIN", false)
            || CardCrawlGame.playerPref.getBoolean("DEFECT_WIN", false);
    }

    // What the death screen's button does for a finished run besides the character unlock: the next ascension level
    // (updateAscensionProgress: a win, or a death in act 4, at the highest level unlocked) and, for a win, the
    // CLASS_WIN flag that opens act 4 once the Ironclad, the Silent and the Defect all have it
    // (CardCrawlGame.doorUnlockScreenCheck, without its door screen). Then the cards and relics the unlock bar has
    // earned (the game grants them at its next launch otherwise: UnlockTracker.retroactiveUnlock in create()).
    @SpirePatch(clz = DeathScreen.class, method = SpirePatch.CONSTRUCTOR, paramtypez = {MonsterGroup.class})
    public static class Progress {
        @SpirePostfixPatch
        public static void Postfix(DeathScreen __instance, MonsterGroup m) {
            if (AbstractDungeon.player == null || !Settings.isStandardRun()) {
                return;
            }
            ascend(__instance, "updateAscensionProgress");
            AbstractPlayer.PlayerClass c = AbstractDungeon.player.chosenClass;
            if (GameOverScreen.isVictory && (c == AbstractPlayer.PlayerClass.IRONCLAD || c == AbstractPlayer.PlayerClass.THE_SILENT
                    || c == AbstractPlayer.PlayerClass.DEFECT)) {
                String key = c.name() + "_WIN";
                if (!CardCrawlGame.playerPref.getBoolean(key, false)) {
                    CardCrawlGame.playerPref.putBoolean(key, true);
                    CardCrawlGame.playerPref.flush();
                    System.out.println("sts2botspeed: " + key);
                }
            }
            unlocks();
        }
    }

    // The same after the Heart (VictoryScreen's button: updateAscensionAndBetaArtProgress).
    @SpirePatch(clz = VictoryScreen.class, method = SpirePatch.CONSTRUCTOR, paramtypez = {MonsterGroup.class})
    public static class HeartProgress {
        @SpirePostfixPatch
        public static void Postfix(VictoryScreen __instance, MonsterGroup m) {
            if (AbstractDungeon.player != null && Settings.isStandardRun()) {
                ascend(__instance, "updateAscensionAndBetaArtProgress");
                unlocks();
            }
        }
    }

    static void ascend(Object screen, String method) {
        try {
            Method up = screen.getClass().getDeclaredMethod(method);
            up.setAccessible(true);
            up.invoke(screen);
            System.out.println("sts2botspeed: " + method + " done");
        } catch (Exception e) {
            System.out.println("sts2botspeed: " + method + " failed: " + e);
        }
    }

    static void unlocks() {
        try {
            UnlockTracker.retroactiveUnlock();
        } catch (Exception e) {
            System.out.println("sts2botspeed: retroactiveUnlock failed: " + e);
        }
    }

    // What CommunicationMod leaves out of its state, added to it. A card's damage and Block as the game has worked them
    // out (Strength, Weak, Dexterity, Frail, stances, Heavy Blade, Perfected Strike ...: the numbers on the card in hand).
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "convertCardToJson", requiredModId = "CommunicationMod", optional = true)
    public static class CardNumbers {
        @SpirePostfixPatch
        public static HashMap<String, Object> Postfix(HashMap<String, Object> __result, AbstractCard card) {
            __result.put("damage", card.damage);
            __result.put("base_damage", card.baseDamage);
            __result.put("block", card.block);
            __result.put("base_block", card.baseBlock);
            __result.put("magic", card.magicNumber);
            __result.put("base_magic", card.baseMagicNumber);
            return __result;
        }
    }

    // The Draft modifier's picks (a daily's): each new screen of three looks like the last to CommunicationMod (the same screen,
    // phase and gold), so it sent no state until its command timed out, and the bot then saw the old cards. Said as a change.
    @SpirePatch(clz = CardRewardScreen.class, method = "draftOpen")
    public static class DraftShown {
        @SpirePostfixPatch
        public static void Postfix(CardRewardScreen __instance) {
            try {
                Class.forName("communicationmod.GameStateListener").getMethod("registerStateChange").invoke(null);
            } catch (Exception e) {
                System.out.println("sts2botspeed: draft state change failed: " + e);
            }
        }
    }

    // The keys for act 4 and whether act 4 is open at all.
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "getGameState", requiredModId = "CommunicationMod", optional = true)
    public static class Keys {
        @SpirePostfixPatch
        public static HashMap<String, Object> Postfix(HashMap<String, Object> __result) {
            HashMap<String, Object> keys = new HashMap<>();
            keys.put("ruby", Settings.hasRubyKey);
            keys.put("emerald", Settings.hasEmeraldKey);
            keys.put("sapphire", Settings.hasSapphireKey);
            __result.put("keys", keys);
            __result.put("final_act_available", Settings.isFinalActAvailable);
            __result.put("daily", Settings.isDailyRun); // (a Daily Climb: sts2botachieve's "start daily")
            return __result;
        }
    }

    // Match and Keep: the card face up while the second one is picked (CommunicationMod lists the face-down cards only).
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "getGameState", requiredModId = "CommunicationMod", optional = true)
    public static class MatchGame {
        @SpirePostfixPatch
        public static HashMap<String, Object> Postfix(HashMap<String, Object> __result) {
            try {
                AbstractRoom room = AbstractDungeon.getCurrRoom();
                if (room != null && room.event instanceof GremlinMatchGame) {
                    Field flipped = GremlinMatchGame.class.getDeclaredField("cardFlipped");
                    Field chosen = GremlinMatchGame.class.getDeclaredField("chosenCard");
                    flipped.setAccessible(true);
                    chosen.setAccessible(true);
                    AbstractCard card = (AbstractCard) chosen.get(room.event);
                    if (flipped.getBoolean(room.event) && card != null) {
                        __result.put("match_first", card.cardID);
                    }
                }
            } catch (Exception e) {
                System.out.println("sts2botspeed: match game failed: " + e);
            }
            return __result;
        }
    }

    // Which elite on the map carries the Emerald Key (the burning one).
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "convertMapRoomNodeToJson", requiredModId = "CommunicationMod", optional = true)
    public static class EmeraldNode {
        @SpirePostfixPatch
        public static HashMap<String, Object> Postfix(HashMap<String, Object> __result, MapRoomNode node) {
            if (node != null && node.hasEmeraldKey) {
                __result.put("emerald_key", true);
            }
            return __result;
        }
    }

    // The Watcher's stance.
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "convertPlayerToJson", requiredModId = "CommunicationMod", optional = true)
    public static class Stance {
        @SpirePostfixPatch
        public static HashMap<String, Object> Postfix(HashMap<String, Object> __result, AbstractPlayer p) {
            if (p != null && p.stance != null) {
                __result.put("stance", p.stance.ID);
            }
            return __result;
        }
    }

    // Surrounded (the Spire Shield and Spear): a card or potion aimed at an enemy turns us to face it, as the game's own click does
    // (AbstractPlayer.playCard, PotionPopUp). CommunicationMod's play and potion commands queue them without that turn, so the
    // Shield, behind us from the start, would hit 50% harder all fight (its Smash: 51 for 34).
    @SpirePatch(cls = "communicationmod.CommandExecutor", method = "executePlayCommand", requiredModId = "CommunicationMod", optional = true)
    public static class FacePlay {
        @SpirePrefixPatch
        public static void Prefix(String[] tokens) {
            try {
                AbstractPlayer p = AbstractDungeon.player;
                if (p == null || tokens == null || tokens.length < 3 || !p.hasPower("Surrounded")) {
                    return;
                }
                int n = Integer.parseInt(tokens[1]);
                n = n == 0 ? 10 : n;
                if (n < 1 || n > p.hand.size()) {
                    return;
                }
                AbstractCard c = p.hand.group.get(n - 1);
                if (c.target == AbstractCard.CardTarget.ENEMY || c.target == AbstractCard.CardTarget.SELF_AND_ENEMY) {
                    face(Integer.parseInt(tokens[2]));
                }
            } catch (Exception e) {
                System.out.println("sts2botspeed: facing failed: " + e);
            }
        }
    }

    @SpirePatch(cls = "communicationmod.CommandExecutor", method = "executePotionCommand", requiredModId = "CommunicationMod", optional = true)
    public static class FacePotion {
        @SpirePrefixPatch
        public static void Prefix(String[] tokens) {
            try {
                if (tokens != null && tokens.length >= 4 && "use".equals(tokens[1])) {
                    face(Integer.parseInt(tokens[3]));
                }
            } catch (Exception e) {
                System.out.println("sts2botspeed: facing failed: " + e);
            }
        }
    }

    static void face(int target) {
        AbstractPlayer p = AbstractDungeon.player;
        if (p == null || !p.hasPower("Surrounded") || AbstractDungeon.getCurrRoom() == null || AbstractDungeon.getCurrRoom().monsters == null) {
            return;
        }
        ArrayList<AbstractMonster> ms = AbstractDungeon.getCurrRoom().monsters.monsters;
        if (target < 0 || target >= ms.size()) {
            return;
        }
        boolean turn = ms.get(target).drawX < p.drawX;
        if (turn != p.flipHorizontal) {
            p.flipHorizontal = turn;
            System.out.println("sts2botspeed: facing " + ms.get(target).id);
        }
    }

    // Who is behind us while Surrounded: the game works it out from where we face (AbstractMonster.applyBackAttack), and the
    // BackAttack mark it shows stays on whoever got it first.
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "convertMonsterToJson", requiredModId = "CommunicationMod", optional = true)
    public static class Behind {
        @SpirePostfixPatch
        public static HashMap<String, Object> Postfix(HashMap<String, Object> __result, AbstractMonster m) {
            AbstractPlayer p = AbstractDungeon.player;
            if (m != null && p != null && p.hasPower("Surrounded")) {
                boolean left = m.drawX < p.drawX;
                __result.put("left", left);
                __result.put("behind", p.flipHorizontal ? !left : left);
            }
            return __result;
        }
    }

    // What each power says (CommunicationMod sends its id, name and amount only).
    @SpirePatch(cls = "communicationmod.GameStateConverter", method = "convertCreaturePowersToJson", requiredModId = "CommunicationMod", optional = true)
    public static class PowerText {
        @SpirePostfixPatch
        public static ArrayList<Object> Postfix(ArrayList<Object> __result, AbstractCreature creature) {
            if (creature == null || creature.powers == null) {
                return __result;
            }
            for (int i = 0; i < __result.size() && i < creature.powers.size(); i++) {
                Object o = __result.get(i);
                AbstractPower p = creature.powers.get(i);
                if (o instanceof HashMap && p != null && p.description != null) {
                    ((HashMap<String, Object>) o).put("description", p.description);
                }
            }
            return __result;
        }
    }
}
