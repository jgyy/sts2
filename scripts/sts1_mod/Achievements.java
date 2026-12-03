package sts2botachieve;

import com.evacipated.cardcrawl.modthespire.lib.SpireInitializer;
import com.evacipated.cardcrawl.modthespire.lib.SpireInstrumentPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePostfixPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePrefixPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpireReturn;
import com.megacrit.cardcrawl.characters.AbstractPlayer;
import com.megacrit.cardcrawl.characters.CharacterManager;
import com.megacrit.cardcrawl.core.CardCrawlGame;
import com.megacrit.cardcrawl.core.Settings;
import com.megacrit.cardcrawl.daily.TimeHelper;
import com.megacrit.cardcrawl.daily.TimeLookup;
import com.megacrit.cardcrawl.dungeons.AbstractDungeon;
import com.megacrit.cardcrawl.helpers.BadWordChecker;
import com.megacrit.cardcrawl.helpers.ModHelper;
import com.megacrit.cardcrawl.helpers.SeedHelper;
import com.megacrit.cardcrawl.random.Random;
import com.megacrit.cardcrawl.screens.stats.AchievementGrid;
import com.megacrit.cardcrawl.unlock.UnlockTracker;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import javassist.CannotCompileException;
import javassist.expr.ExprEditor;
import javassist.expr.FieldAccess;

// Steam achievements in a modded game. ModTheSpire sets Settings.isModded, and UnlockTracker.unlockAchievement and
// unlockLuckyDay return at once when it is set, so nothing earned reaches Steam (or the game's own achievement record).
// Here isModded reads as false in those two methods and nowhere else: the other rules stay (a seeded, daily or trial run
// earns nothing in unlockAchievement, as in the unmodded game).
@SpireInitializer
public class Achievements {
    public static void initialize() {
        System.out.println("sts2botachieve: achievements on in a modded game");
    }

    @SpirePatch(clz = UnlockTracker.class, method = "unlockAchievement")
    public static class Unlock {
        @SpireInstrumentPatch
        public static ExprEditor Instrument() {
            return new NotModded();
        }
    }

    @SpirePatch(clz = UnlockTracker.class, method = "unlockLuckyDay")
    public static class LuckyDay {
        @SpireInstrumentPatch
        public static ExprEditor Instrument() {
            return new NotModded();
        }
    }

    static class NotModded extends ExprEditor {
        @Override
        public void edit(FieldAccess f) throws CannotCompileException {
            if (f.isReader() && f.getClassName().equals(Settings.class.getName()) && f.getFieldName().equals("isModded")) {
                f.replace("$_ = false;");
            }
        }
    }

    // Once the game is up: every achievement the game's record holds is sent to Steam again (a no-op there for one it has),
    // so one earned while Steam was not running (SteamIntegration then has no stats to set) still reaches it later.
    @SpirePatch(clz = CardCrawlGame.class, method = "create")
    public static class Resend {
        @SpirePostfixPatch
        public static void Postfix(CardCrawlGame __instance) {
            if (CardCrawlGame.publisherIntegration == null || !CardCrawlGame.publisherIntegration.isInitialized()) {
                System.out.println("sts2botachieve: no Steam, nothing sent");
                return;
            }
            int sent = 0, all = 0;
            try {
                for (Field k : AchievementGrid.class.getDeclaredFields()) {
                    if (k.getType() != String.class || !Modifier.isStatic(k.getModifiers()) || !k.getName().endsWith("_KEY")) {
                        continue;
                    }
                    String key = (String) k.get(null);
                    all += 1;
                    if (UnlockTracker.isAchievementUnlocked(key)) {
                        CardCrawlGame.publisherIntegration.unlockAchievement(key);
                        sent += 1;
                    }
                }
            } catch (Exception e) {
                System.out.println("sts2botachieve: resend failed: " + e);
            }
            System.out.println("sts2botachieve: " + sent + " of " + all + " achievements in the game's record, sent to Steam");
            TimeLookup.fetchDailyTimeAsync(); // (today's date for the Daily Climb, as the Daily screen asks for it)
        }
    }

    // The Daily Climb (My Lucky Day: win one), by CommunicationMod's "start daily": set up as the main menu's Daily screen does
    // (DailyScreen.determineLoadout, then its Embark button). The game allows one a day (the daily prefs' LAST_DAILY, written as a
    // daily run ends; the Daily screen then refuses another), so "start daily" is refused the same way and CommunicationMod says
    // the command is invalid. Any other start first clears what a daily left set.
    @SpirePatch(cls = "communicationmod.CommandExecutor", method = "executeStartCommand", requiredModId = "CommunicationMod", optional = true)
    public static class Daily {
        @SpirePrefixPatch
        public static SpireReturn<Void> Prefix(String[] tokens) {
            if (tokens == null || tokens.length < 2 || !"daily".equalsIgnoreCase(tokens[1])) {
                if (Settings.isDailyRun) {
                    Settings.isDailyRun = false;
                    ModHelper.setModsFalse();
                }
                return SpireReturn.Continue();
            }
            long day = TimeHelper.daySince1970();
            if (!TimeHelper.isTimeSet || Settings.dailyPref.getLong("LAST_DAILY", 0) == day) {
                System.out.println("sts2botachieve: no daily to start (date known " + TimeHelper.isTimeSet + ", day " + day + ")");
                return SpireReturn.Continue();
            }
            Settings.specialSeed = day;
            AbstractDungeon.isAscensionMode = false;
            AbstractDungeon.ascensionLevel = 0;
            Random rng = new Random(day);
            AbstractPlayer who = CardCrawlGame.characterManager.getRandomCharacter(rng);
            Settings.seed = rng.randomLong();
            if (BadWordChecker.containsBadWord(SeedHelper.getString(Settings.seed))) {
                Settings.seed = SeedHelper.generateUnoffensiveSeed(rng);
            }
            Settings.seedSet = false;
            AbstractDungeon.generateSeeds();
            ModHelper.setTodaysMods(day, who.chosenClass);
            CardCrawlGame.chosenCharacter = who.chosenClass;
            Settings.isTrial = false;
            Settings.isDailyRun = true;
            Settings.dailyDate = day;
            Settings.isEndless = false;
            CardCrawlGame.startOver = true; // (from here as CommunicationMod's own start)
            CardCrawlGame.mainMenuScreen.isFadingOut = true;
            CardCrawlGame.mainMenuScreen.fadeOutMusic();
            new CharacterManager().setChosenCharacter(who.chosenClass);
            try {
                Class.forName("communicationmod.GameStateListener").getMethod("resetStateVariables").invoke(null);
            } catch (Exception e) {
                System.out.println("sts2botachieve: resetStateVariables failed: " + e);
            }
            System.out.println("sts2botachieve: daily climb " + day + " as " + who.chosenClass + ", mods " + ModHelper.getEnabledModIDs());
            return SpireReturn.Return(null);
        }
    }
}
