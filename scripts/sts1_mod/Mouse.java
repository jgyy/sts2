package sts2botmouse;

import com.badlogic.gdx.graphics.Color;
import com.badlogic.gdx.graphics.Pixmap;
import com.badlogic.gdx.graphics.Texture;
import com.badlogic.gdx.graphics.g2d.SpriteBatch;
import com.evacipated.cardcrawl.modthespire.lib.SpireInitializer;
import com.evacipated.cardcrawl.modthespire.lib.SpirePatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePostfixPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpirePrefixPatch;
import com.evacipated.cardcrawl.modthespire.lib.SpireReturn;
import com.megacrit.cardcrawl.cards.AbstractCard;
import com.megacrit.cardcrawl.characters.AbstractPlayer;
import com.megacrit.cardcrawl.core.GameCursor;
import com.megacrit.cardcrawl.core.Settings;
import com.megacrit.cardcrawl.dungeons.AbstractDungeon;
import com.megacrit.cardcrawl.helpers.Hitbox;
import com.megacrit.cardcrawl.helpers.input.InputHelper;
import com.megacrit.cardcrawl.map.MapRoomNode;
import com.megacrit.cardcrawl.monsters.AbstractMonster;
import com.megacrit.cardcrawl.potions.AbstractPotion;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Random;
import java.util.function.Supplier;

// A mouse of the bot's own (--mouse: this mod is loaded only then), so that watching it play looks like a person playing. The game
// reads where the pointer is from InputHelper, so setting that moves the game's own gauntlet cursor, and the game does
// the rest itself: cards rise under it, buttons light up, a picked-up card follows it and the targeting arrow points at
// it. A command from CommunicationMod is held back while the pointer goes there, then handed back to be carried out as
// ever. No click is ever given to the game: it is the command that acts.
@SpireInitializer
public class Mouse {
    static final float HOLD_LIMIT = 4.0f; // seconds a gesture may take before it is given up (the relay waits 5)
    static final long IDLE_NS = 15_000_000_000L; // without a command this long, the real mouse is the player's again
    static final float RING_SECONDS = 0.35f;

    static float x = -1.0f, y = -1.0f; // where the pointer is, in the game's pixels (from the bottom left)
    static boolean down = false;
    static long lastCommand = 0L;

    static final ArrayList<Step> steps = new ArrayList<>();
    static int at = 0;
    static boolean started = false;
    static long stepStart = 0L, gestureStart = 0L;
    static float seconds, fromX, fromY, bendX, bendY;
    static String held = null;     // the command waiting for the pointer
    static String released = null; // ... and handed back to CommunicationMod
    static AbstractCard dragged = null;
    static boolean potionArrow = false;

    static long clickAt = 0L;
    static float clickX, clickY;
    static Texture ring = null;
    static final Random random = new Random();

    public static void initialize() {
        System.out.println("sts2botmouse: pointer on");
    }

    // One thing the pointer does: go somewhere (to != null) or stay for a while, with something at its start and its end.
    static final class Step {
        float wait;
        Supplier<float[]> to;
        Runnable start, end;

        Step(float wait, Supplier<float[]> to, Runnable start, Runnable end) {
            this.wait = wait;
            this.to = to;
            this.start = start;
            this.end = end;
        }
    }

    static void move(Supplier<float[]> to) {
        steps.add(new Step(0.0f, to, null, null));
    }

    static void pause(float wait) {
        steps.add(new Step(wait, null, null, null));
    }

    static void run(Runnable what) {
        steps.add(new Step(0.0f, null, what, null));
    }

    static void press() {
        run(() -> down = true);
        pause(0.07f);
    }

    static void release() {
        run(() -> {
            down = false;
            clickAt = System.nanoTime();
            clickX = x;
            clickY = y;
        });
        pause(0.06f);
    }

    static void click(Supplier<float[]> to) {
        if (to == null) {
            return;
        }
        move(to);
        pause(0.09f);
        press();
        release();
    }

    // Where a hitbox is now (null: there is none, and the pointer stays).
    static Supplier<float[]> hb(Hitbox h) {
        return h == null ? null : () -> new float[] {h.cX, h.cY};
    }

    static Supplier<float[]> hbOf(Object owner, String field) {
        if (owner == null) {
            return null;
        }
        Object h = field(owner, field);
        return h instanceof Hitbox ? hb((Hitbox) h) : null;
    }

    static Supplier<float[]> spot(float fx, float fy) {
        float px = Settings.WIDTH * fx + (random.nextFloat() - 0.5f) * 60.0f * Settings.scale;
        float py = Settings.HEIGHT * fy + (random.nextFloat() - 0.5f) * 40.0f * Settings.scale;
        return () -> new float[] {px, py};
    }

    static Field find(Class<?> type, String name) {
        for (Class<?> c = type; c != null; c = c.getSuperclass()) {
            try {
                Field f = c.getDeclaredField(name);
                f.setAccessible(true);
                return f;
            } catch (NoSuchFieldException e) {
                // (a field of a parent class)
            }
        }
        return null;
    }

    static Object field(Object owner, String name) {
        try {
            Field f = find(owner.getClass(), name);
            return f == null ? null : f.get(owner);
        } catch (Exception e) {
            System.out.println("sts2botmouse: no field " + name + ": " + e);
            return null;
        }
    }

    static void set(Object owner, String name, Object value) {
        try {
            Field f = find(owner.getClass(), name);
            if (f != null) {
                f.set(owner, value);
            }
        } catch (Exception e) {
            System.out.println("sts2botmouse: cannot set " + name + ": " + e);
        }
    }

    // A static method of CommunicationMod's (not on our build's classpath), public or not.
    static Object comm(String type, String name) throws Exception {
        Method m = Class.forName("communicationmod." + type).getDeclaredMethod(name);
        m.setAccessible(true);
        return m.invoke(null);
    }

    @SuppressWarnings("unchecked")
    static <T> T at(String type, String name, int i) throws Exception {
        ArrayList<T> list = (ArrayList<T>) comm(type, name);
        return i >= 0 && i < list.size() ? list.get(i) : null;
    }

    // The gesture for a command; false for one with nothing to show.
    static boolean plan(String command) throws Exception {
        String[] t = command.toLowerCase().trim().split("\\s+");
        String verb = t[0];
        if (!Arrays.asList("play", "end", "potion", "choose", "confirm", "proceed", "cancel", "return", "skip", "leave").contains(verb)) {
            return false;
        }
        AbstractPlayer p = AbstractDungeon.player;
        if (p == null || AbstractDungeon.getCurrRoom() == null) {
            return false;
        }
        if (verb.equals("play") && t.length >= 2) {
            play(p, Integer.parseInt(t[1]), t.length >= 3 ? Integer.parseInt(t[2]) : -1);
        } else if (verb.equals("end")) {
            click(hbOf(AbstractDungeon.overlayMenu.endTurnButton, "hb"));
        } else if (verb.equals("potion") && t.length >= 3) {
            potion(p, t[1].equals("use"), Integer.parseInt(t[2]), t.length >= 4 ? Integer.parseInt(t[3]) : -1);
        } else if (verb.equals("choose") && t.length >= 2) {
            click(choice(String.join(" ", Arrays.copyOfRange(t, 1, t.length))));
        } else if (verb.equals("confirm") || verb.equals("proceed")) {
            click(confirmButton());
        } else {
            click(cancelButton());
        }
        return !steps.isEmpty();
    }

    static AbstractMonster monster(int i) {
        if (AbstractDungeon.getCurrRoom().monsters == null) {
            return null;
        }
        ArrayList<AbstractMonster> all = AbstractDungeon.getCurrRoom().monsters.monsters;
        return i >= 0 && i < all.size() ? all.get(i) : null;
    }

    // A card is picked up and dragged: onto the enemy it is aimed at, or up onto the field.
    static void play(AbstractPlayer p, int number, int target) {
        int i = (number == 0 ? 10 : number) - 1;
        if (i < 0 || i >= p.hand.size()) {
            return;
        }
        AbstractCard card = p.hand.group.get(i);
        boolean aimed = card.target == AbstractCard.CardTarget.ENEMY || card.target == AbstractCard.CardTarget.SELF_AND_ENEMY;
        AbstractMonster m = aimed ? monster(target) : null;
        move(hb(card.hb));
        pause(0.14f);
        press();
        run(() -> pickUp(p, card));
        pause(0.06f);
        if (m != null) {
            move(spot(0.47f, 0.42f)); // (out of the hand: the game turns the drag into its targeting arrow)
            move(hb(m.hb));
            pause(0.18f);
        } else {
            move(spot(0.5f, 0.55f));
            pause(0.1f);
        }
        release();
        run(Mouse::drop);
    }

    // As the game's own number keys pick a card up (AbstractPlayer.manuallySelectCard).
    static void pickUp(AbstractPlayer p, AbstractCard card) {
        if (!p.hand.group.contains(card)) {
            return;
        }
        try {
            Method pick = AbstractPlayer.class.getDeclaredMethod("manuallySelectCard", AbstractCard.class);
            pick.setAccessible(true);
            pick.invoke(p, card);
            set(p, "hoverStartLine", y + 140.0f * Settings.scale);
            set(p, "isHoveringCard", false); // (or the game drops a card the pointer runs ahead of)
            dragged = card;
        } catch (Exception e) {
            System.out.println("sts2botmouse: cannot pick the card up: " + e);
        }
    }

    // The card is let go before the command plays it.
    static void drop() {
        AbstractPlayer p = AbstractDungeon.player;
        if (p != null && dragged != null && (p.isDraggingCard || p.inSingleTargetMode)) {
            p.releaseCard();
        }
        dragged = null;
        down = false;
    }

    // The potion is clicked, then Use or Discard on the little menu it opens, then its target.
    static void potion(AbstractPlayer p, boolean use, int slot, int target) {
        if (slot < 0 || slot >= p.potions.size()) {
            return;
        }
        AbstractPotion potion = p.potions.get(slot);
        Object menu = field(AbstractDungeon.topPanel, "potionUi");
        click(hb(potion.hb));
        if (menu != null) {
            run(() -> AbstractDungeon.topPanel.potionUi.open(slot, potion));
            pause(0.12f);
            click(hbOf(menu, use ? "hbTop" : "hbBot"));
            run(() -> closePotionMenu());
        }
        AbstractMonster m = use ? monster(target) : null;
        if (m != null) {
            run(() -> aimPotion(true));
            move(hb(m.hb));
            pause(0.18f);
            release();
            run(() -> aimPotion(false));
        }
    }

    static void closePotionMenu() {
        AbstractDungeon.topPanel.potionUi.close();
        AbstractDungeon.topPanel.selectPotionMode = false;
    }

    static void aimPotion(boolean aim) {
        potionArrow = aim;
        AbstractDungeon.topPanel.potionUi.targetMode = aim;
        AbstractDungeon.topPanel.selectPotionMode = aim;
        GameCursor.hidden = aim;
    }

    // Where the thing `choose` names is on the screen, by the screen CommunicationMod says we are on.
    @SuppressWarnings("unchecked")
    static Supplier<float[]> choice(String what) throws Exception {
        ArrayList<String> names = (ArrayList<String>) comm("ChoiceScreenUtils", "getCurrentChoiceList");
        int i = names.indexOf(what);
        if (i < 0) {
            i = Integer.parseInt(what);
        }
        String screen = String.valueOf(comm("ChoiceScreenUtils", "getCurrentChoiceType"));
        switch (screen) {
            case "EVENT": {
                Object button = at("ChoiceScreenUtils", "getActiveEventButtons", i);
                return button == null ? null : hbOf(button, "hb");
            }
            case "CHEST":
                return hbOf(field(AbstractDungeon.getCurrRoom(), "chest"), "hb");
            case "SHOP_ROOM":
                return hbOf(field(AbstractDungeon.getCurrRoom(), "merchant"), "hb");
            case "REST": {
                Object button = at("ChoiceScreenUtils", "getValidRestRoomButtons", i);
                return button == null ? null : hbOf(button, "hb");
            }
            case "CARD_REWARD": {
                ArrayList<AbstractCard> cards = AbstractDungeon.cardRewardScreen.rewardGroup;
                return i >= 0 && i < cards.size() ? hb(cards.get(i).hb) : hbOf(field(AbstractDungeon.cardRewardScreen, "bowlButton"), "hb");
            }
            case "COMBAT_REWARD": {
                ArrayList<?> rewards = AbstractDungeon.combatRewardScreen.rewards;
                return i >= 0 && i < rewards.size() ? hbOf(rewards.get(i), "hb") : null;
            }
            case "MAP": {
                if (Boolean.TRUE.equals(comm("ChoiceScreenUtils", "bossNodeAvailable"))) {
                    return hbOf(field(AbstractDungeon.dungeonMapScreen, "map"), "bossHb");
                }
                MapRoomNode node = at("ChoiceScreenUtils", "getMapScreenNodeChoices", i);
                return node == null ? null : hb(node.hb);
            }
            case "BOSS_REWARD": {
                ArrayList<?> relics = AbstractDungeon.bossRelicScreen.relics;
                return i >= 0 && i < relics.size() ? hbOf(relics.get(i), "hb") : null;
            }
            case "SHOP_SCREEN": {
                Object item = at("ChoiceScreenUtils", "getAvailableShopItems", i);
                if (item instanceof String) { // ("purge": the card removal service)
                    Object shop = AbstractDungeon.shopScreen;
                    float px = (Float) field(shop, "purgeCardX"), py = (Float) field(shop, "purgeCardY");
                    return () -> new float[] {px, py};
                }
                if (item instanceof AbstractCard) {
                    return hb(((AbstractCard) item).hb);
                }
                Object ware = item == null ? null : field(item, "relic") != null ? field(item, "relic") : field(item, "potion");
                return ware == null ? null : hbOf(ware, "hb");
            }
            case "GRID": {
                AbstractCard card = at("ChoiceScreenUtils", "getGridScreenCards", i);
                return card == null ? null : hb(card.hb);
            }
            case "HAND_SELECT": {
                ArrayList<AbstractCard> hand = AbstractDungeon.player.hand.group;
                return i >= 0 && i < hand.size() ? hb(hand.get(i).hb) : null;
            }
            default:
                return null;
        }
    }

    static String screenUp() {
        return AbstractDungeon.isScreenUp ? AbstractDungeon.screen.name() : "NONE";
    }

    static Supplier<float[]> confirmButton() {
        switch (screenUp()) {
            case "GRID":
                return hbOf(AbstractDungeon.gridSelectScreen.confirmButton, "hb");
            case "HAND_SELECT":
                return hbOf(AbstractDungeon.handCardSelectScreen.button, "hb");
            case "DEATH":
                return hbOf(field(AbstractDungeon.deathScreen, "returnButton"), "hb");
            case "VICTORY":
                return hbOf(field(AbstractDungeon.victoryScreen, "returnButton"), "hb");
            default:
                return hbOf(AbstractDungeon.overlayMenu.proceedButton, "hb");
        }
    }

    static Supplier<float[]> cancelButton() {
        switch (screenUp()) {
            case "CARD_REWARD":
                return hbOf(field(AbstractDungeon.cardRewardScreen, "skipButton"), "hb");
            case "BOSS_REWARD":
                return hbOf(field(AbstractDungeon.bossRelicScreen, "cancelButton"), "hb");
            default:
                return hbOf(AbstractDungeon.overlayMenu.cancelButton, "hb");
        }
    }

    // The pointer's way to its target: faster in the middle than at its ends, along a slight curve, like a hand's.
    static void advance() {
        if (steps.isEmpty()) {
            return;
        }
        long now = System.nanoTime();
        if ((now - gestureStart) / 1e9f > HOLD_LIMIT) {
            finish();
            return;
        }
        Step step = steps.get(at);
        if (!started) {
            started = true;
            stepStart = now;
            seconds = step.wait;
            if (step.start != null) {
                step.start.run();
            }
            float[] to = step.to == null ? null : step.to.get();
            if (to != null) {
                fromX = x;
                fromY = y;
                float dx = to[0] - x, dy = to[1] - y;
                float far = (float) Math.sqrt(dx * dx + dy * dy);
                seconds = (0.11f + 0.28f * Math.min(1.0f, far / (1400.0f * Settings.scale))) * (0.85f + 0.3f * random.nextFloat());
                float bend = (random.nextFloat() - 0.5f) * 0.22f;
                bendX = -dy * bend;
                bendY = dx * bend;
            }
        }
        float done = seconds <= 0.0f ? 1.0f : Math.min(1.0f, (now - stepStart) / 1e9f / seconds);
        float[] to = step.to == null ? null : step.to.get(); // (asked each frame: a card rising under the pointer moves)
        if (to != null) {
            float e = done * done * done * (done * (done * 6.0f - 15.0f) + 10.0f);
            float tx = Math.max(2.0f, Math.min(Settings.WIDTH - 2.0f, to[0]));
            float ty = Math.max(2.0f, Math.min(Settings.HEIGHT - 2.0f, to[1]));
            float arc = 4.0f * e * (1.0f - e) * 0.5f;
            x = fromX + (tx - fromX) * e + bendX * arc;
            y = fromY + (ty - fromY) * e + bendY * arc;
        }
        if (done >= 1.0f) {
            if (step.end != null) {
                step.end.run();
            }
            started = false;
            at += 1;
            if (at >= steps.size()) {
                finish();
            }
        }
    }

    // The gesture is over (or given up): hand the command back to CommunicationMod.
    static void finish() {
        steps.clear();
        at = 0;
        started = false;
        try {
            if (dragged != null) {
                drop();
            }
            if (potionArrow) {
                aimPotion(false);
            }
        } catch (Exception e) {
            System.out.println("sts2botmouse: " + e);
        }
        down = false;
        if (held != null) {
            released = held;
            held = null;
            try {
                Class.forName("communicationmod.CommunicationMod").getMethod("queueCommand", String.class).invoke(null, released);
            } catch (Exception e) {
                System.out.println("sts2botmouse: the command was lost: " + released + ": " + e);
            }
        }
    }

    @SpirePatch(clz = InputHelper.class, method = "updateFirst")
    public static class Input {
        @SpirePostfixPatch
        public static void Postfix() {
            if (lastCommand == 0L || (steps.isEmpty() && System.nanoTime() - lastCommand > IDLE_NS)) {
                return;
            }
            try {
                advance();
            } catch (Exception e) {
                System.out.println("sts2botmouse: gesture failed: " + e);
                finish();
            }
            InputHelper.mX = Math.round(x);
            InputHelper.mY = Math.round(y);
            InputHelper.isMouseDown = down;
            InputHelper.isMouseDown_R = false;
            InputHelper.justClickedLeft = false;
            InputHelper.justClickedRight = false;
            InputHelper.justReleasedClickLeft = false;
            InputHelper.justReleasedClickRight = false;
            InputHelper.touchDown = false;
            InputHelper.touchUp = false;
        }
    }

    @SpirePatch(cls = "communicationmod.CommandExecutor", method = "executeCommand", requiredModId = "CommunicationMod", optional = true)
    public static class Hold {
        @SpirePrefixPatch
        public static SpireReturn<Boolean> Prefix(String command) {
            if (command.equals(released)) {
                released = null;
                return SpireReturn.Continue();
            }
            String verb = command.trim().toLowerCase();
            if (verb.startsWith("state") || verb.startsWith("wait")) {
                return SpireReturn.Continue();
            }
            if (x < 0.0f) {
                x = Settings.WIDTH * 0.5f;
                y = Settings.HEIGHT * 0.35f;
            }
            lastCommand = System.nanoTime();
            if (!steps.isEmpty()) {
                finish(); // (a second command while one is being shown: the first goes now)
            }
            try {
                if (plan(command)) {
                    held = command;
                    gestureStart = System.nanoTime();
                    return SpireReturn.Return(false); // (not yet carried out: CommunicationMod keeps waiting for it)
                }
            } catch (Exception e) {
                System.out.println("sts2botmouse: nothing shown for '" + command + "': " + e);
                steps.clear();
            }
            return SpireReturn.Continue();
        }
    }

    // A ring spreading from where it clicked.
    @SpirePatch(clz = GameCursor.class, method = "render")
    public static class Ring {
        @SpirePrefixPatch
        public static void Prefix(GameCursor __instance, SpriteBatch sb) {
            float age = (System.nanoTime() - clickAt) / 1e9f / RING_SECONDS;
            if (clickAt == 0L || age >= 1.0f) {
                return;
            }
            if (ring == null) {
                Pixmap map = new Pixmap(64, 64, Pixmap.Format.RGBA8888);
                map.setColor(Color.WHITE);
                for (int r = 26; r <= 30; r++) {
                    map.drawCircle(32, 32, r);
                }
                ring = new Texture(map);
                ring.setFilter(Texture.TextureFilter.Linear, Texture.TextureFilter.Linear);
                map.dispose();
            }
            float size = (30.0f + 60.0f * age) * Settings.scale;
            Color was = sb.getColor().cpy();
            sb.setColor(1.0f, 0.88f, 0.45f, 0.9f * (1.0f - age));
            sb.draw(ring, clickX - size / 2.0f, clickY - size / 2.0f, size, size);
            sb.setColor(was);
        }
    }
}
