# Model runs: what the simulator says

**Latest round (2026-11-28, round 7): the Fool joins the model runs.** 23,000 runs of his at **Ascension 9** gave him a
card table of his own, the step the other five took in rounds 3-5; until then his cards were rated by one writer's tiers
alone. A run's **score** is the floor it ended on, plus 15 for a win (one point is about one floor).
[Round 6](#round-6-2026-11-27) follows, then [round 5](#round-5-2026-11-26), [round 4](#round-4-2026-11-26),
[round 3](#round-3-2026-11-26), the batches of [2026-11-25](#batches-of-2026-11-25) and the A5 batches
[further down](#earlier-5000-runs-at-ascension-5).

## Round 7 (2026-11-28): the Fool

- **The model now plays the Fool** (`src/sim/content/fool.rs`): Arrows and Impale (a Shot needs a free Arrow; it stands in
  its target for three Attack hits or until it dies), Aim (on every hit of a Shot, as the live logs show), Stretch,
  Melodies and the Powers that pay on a new one, Ki Verse, Sadness and Joy. His cards are **as the game v0.114.0 has
  them**, read from the mod's wiki: 53 of v0.111.1's 84 had changed (Growth, Trick Shot, Tune, Wah Ki, Recall and Arrow
  Stab rewritten, Wah Cho Ki at 2 energy, Heavy Shot 16 damage with Aim 3 times), Twin Shot and Optimism are new and
  Rapid Shot is gone. Mythic Form (Tarot cards), Florescence and Encore are left out of his pool.
- **The model Fool is the live one**: at A9, no card table, 3,000 runs: 0.2% won, act 1 boss 53%, act 2 boss 19%, act 3
  boss 4%; live on 2026-11-28: 0 of 215 won, 62%, 27%, 0 of 21.
- **His card table** (shipped): one round from runs without it, a second from runs that played it (`--onto ... --table
  1`); a third went back (-0.4 ± 0.6). Against no table, 2,000 pairs on fresh seeds (900000): **+6.6 ± 0.5 floors**,
  wins 0.1% → 1.8%, act 1 boss 53% → 75%, act 2 boss 19% → 41%, act 3 boss 4% → 9%. It ranks Hobbling Shot, Sky Shot,
  Wah Cho, Wah Cho Ki and Melodic Shot first and Song Path, Quick Shot, Harmonic Shield, Nock and Vitriol last, and
  agrees with the live per-card record where the writer's tiers did not: over the 44 cards with 30+ live picks the
  pick-weighted correlation is **+0.58** for the table and -0.04 for the tiers.
- **Found on the way:** the planner read v0.114's Ki Verse ("The next "Wah" or "Cho" card ...") as a blank card, its
  pattern wanting the old "Wah", "Cho", or "Ki" (fixed in `cards::parse`).

```sh
sim run --character FOOL --runs 3000 --seed 91000 --ascension 9 --out fA.jsonl
sim prior fA.jsonl --onto src/run/model_cards.json --out F1.json
sim run --character FOOL --runs 3000 --seed 300000 --ascension 9 --set model_table=1 --alt-cards F1.json --out fR.jsonl
sim prior fR.jsonl --onto F1.json --table 1 --out F2.json                          # shipped as src/run/model_cards.json
sim run --character FOOL --runs 2000 --seed 900000 --ascension 9 [--set model_table=1 --alt-cards F2.json] --out y.jsonl
scripts audit/simcards FOOLISH_SHOT ...                                           # what the model does with each card
```

## Round 6 (2026-11-27)

- **Slay the Spire 2's table stays as it was.** Updating it with the runs of the bot as it was: +0.09 ± 0.72 and
  -0.58 ± 0.70 floors on the two batches (wins 11.4% against 9.1%, then 9.9% against 9.8%). Nothing in it.
- **The table has locked most cards out, and trying them again did not pay.** In 200 runs a character the 15 most
  picked cards are 71-77% of all picks, and about 48 cards of 80 are picked twice or less: among them Flame Barrier and
  Iron Wave. The table learns from picks alone, so a card it has put below the bar can never speak for itself again.
  Tried: the 146 such cards the bot's own rating thinks well of (4.0 or more, or 5 Block) put back at 0
  (`sim prior --forgive 2`), a batch played with that table, and the table re-learned from those runs. Some came back
  (Pommel Strike -3.0 → +1.4, Buffer +1.1, Skewer +1.0 and Shared Fate +1.0), but the re-learned table played worse than
  the plain update: **-1.2 ± 0.7** floors (and -1.8 ± 0.7 against the shipped table). One round of 130 runs a character is
  not enough to tell the cards worth having from the rest, and what it costs to try them is not won back. `--forgive`
  is removed; the lock-in is real and still there.
- **Tried and dropped** (each a `--vary` setting, then removed). The second figure of each rule is the batch on fresh
  seeds: what looked best on the first did not come back.

| Rule | StS2 A8 (2,000, then 2,000) |
|---|---|
| Our HP weighs 1.35 times as much in a boss fight (`boss_caution`) | +0.5 ± 0.7, then -1.0 ± 0.7 |
| ... 0.75 times as much | 0.0 ± 0.7, then -0.3 ± 0.7 |
| An act 1 elite is a starter deck's fight up to row 5, not row 8 (`early_rows`) | +0.4 ± 0.6, then +0.1 ± 0.6 |
| The route planner prices a fight at what this run's fights have cost (`own_cost`; first batch only) | -0.8 ± 0.6 (the Regent -3.0) |

- **Settings** in the same batches: `elite_worth` 6 and 10 against the default 2.5: -0.2 and -1.0 ± 0.7. No change.
- **What the runs of the bot as it was show** (1,000 at A8; a lost fight now logs the share of enemy HP left,
  `foe_left`): the act 2 boss is beaten 65% of the time and the act 3 boss 25%; 0.4 elites a run.
- **Where the bot stands now.** Slay the Spire 2 at A8, unchanged this round (1,000 runs, seed 60000): wins Necrobinder
  14%, Silent 13.5%, Defect 13%, Ironclad 6.5%, Regent 2.5% (9.9%).

```sh
sim run --character all --runs 200 --seed 60000 --ascension 8 --out base_sts2.jsonl   # the bot as it was
sim prior base_sts2.jsonl --onto src/run/model_cards.json --out E.json                 # (not shipped: nothing in it)
sim run --character all --runs 400 --seed 62000 --ascension 8 --vary --alt-cards E.json,F.json \
  --only model_table,boss_caution,early_rows,own_cost,elite_worth --grid elite_worth=6,10 --out var_sts2.jsonl   # (F: E with the buried cards at 0; the second batch: seed 64000)
sim prior var_sts2.jsonl --onto F.json --table 2 --out G.json                                      # the table that tried them, re-learned
```

## Round 5 (2026-11-26)

- **The model was wrong about two dozen cards, and the card table had learned it.** The shipped table (round 4's) had
  the Silent's **Grand Finale** at its +3 cap: no "Can only be played if" held in Slay the Spire 2's model, so it was 60
  damage to all enemies for nothing whenever drawn (+7.5 floors a pick at A8). At `model_lean` 2 that is 6 rating points,
  and on the corrected model 29% of the Silent's decks took it and it beat the act 3 boss 10% of the time (2% and 25%
  with the corrected table). An audit that plays every card with a drawback or a pile clause in a model fight
  (`scripts audit/simcards`) found the rest: **Bone Shards** left Osty alive and **Fight Me** gave the enemy no
  Strength (both at +3); statuses cards put in our piles were never added (Fight Through's two Wounds, +3; Boost Away,
  Gunk Up, Overclock, Turbo), nor copies (Adaptive Strike, Undeath), Colorless cards (Bundle of Joy, Manifest Authority,
  Quasar), Stoke's new hand or cards moved between piles (Dredge, Graveblast, All for One, Secret Technique, Cosmic
  Indifference, Thrash, Foregone Conclusion, Nightmare); this turn's Focus never counted (Hotfix, Hyperbeam). The Ancients' Philosopher's Stone and
  Pandora's Box were titled so that the bot's own relic table never knew them. All fixed; those 25 cards start again
  from 0 in the table, and what the runs on the corrected model say of them is theirs.
- **The planner was blind to two of them in the live game as well:** an enemy's Strength gained (Fight Me) and the
  statuses a card puts in our piles (Fight Through, Boost Away, Gunk Up, Overclock and Turbo) now cost what a lasting Strength loss gains and what
  `battle.junk_cost` prices a dead card at, as Debris already did.
- **The bot before and after**, 200 runs a character on seeds nothing was chosen on (54000 and 55000), the corrected
  model, settings fixed: "before" is the bot as it was (commit 28bddab: the round-4 table, every setting as it was),
  "after" the bot now (the table rebuilt below, `belt_spare` 0, the planner's two new prices).

| | Slay the Spire 2, A8 (1,000 pairs) |
|---|---|
| **The bot after** | **+1.83 ± 0.97 floors** (95%); wins 5.7% → 9.5% |

  In Slay the Spire 2 the Defect gains most (+5.2 ± 2.5, wins 5.5% → 13.0%), then the Silent (+2.2), Necrobinder
  (+1.3) and Regent (+1.2, each ± 1.9-2.1; the Ironclad -0.6 ± 2.3), and every act 2 and 3 boss but the Queen falls more
  often: **the Knowledge Demon 35% → 53%**, the Kaiser Crab 67% → 74%, the Insatiable 60% → 67%, the Test Subject 16% →
  27%, the Aeonglass 22% → 29% (the Queen 16% → 17%); the act 2 boss ends 27% of runs, not 35%.

- **The card table, rebuilt on the corrected model.** C: the shipped table plus what the 2,700 runs of the bot as it was
  say (`sim prior --onto`; those runs were on the old model, so the 25 cards were reset). D, shipped: C plus what the
  1,025 + 800 runs that played C on the corrected model say (`--table 1`). In the varied batch C against the shipped
  table: +0.42 ± 0.56 floors, all of it the Silent's (+3.5 ± 1.2, 99%; wins 3.6% → 11.2%: Grand Finale). What moved
  most from the old table to D: Fight Through +3.0 → -0.6, Hyperbeam +1.7 → -1.2, Go for
  the Eyes -0.6 → +2.4 and Adaptive Strike -1.6 → +0.7 for the Defect; Undeath +3.0 → +0.4, Bone Shards +3.0 → +1.5 and
  Graveblast -0.6 → -3.0 for the Necrobinder; Fight Me +3.0 → +2.4, Inflame, Impervious and Battle Trance to +3.0, Bully
  +1.6 → -1.0 for the Ironclad; Orbit +0.3 → -2.6 for the Regent; Grand Finale +3.0 → 0, Dash to +3.0 for the Silent.
- **A full belt is no reason to drink in a hallway fight** (`belt_spare` 0, in `learn.GAME_DEFAULTS`): **+1.23 ± 0.57
  floors** (95%) in the varied batch, ahead for four characters of five. Hallway fights drank half as many potions
  (0.11 → 0.06 a fight) for no more HP lost (9.6% of Max HP a fight either way), and the act 2 boss was beaten 63% of the
  time instead of 54%. It is a default, and not among the live choices.
- **Tried and dropped** (each a `--vary` setting, then removed):

| Rule | StS2 A8 (2,000) |
|---|---|
| An elite away from the boss gets the whole belt, as a boss does (`elite_potions`) | +0.5 ± 0.55 |
| What arriving hurt costs at a boss halved in the route planner, and the rest before the boss with it (`hp_fear` 0.5) | -0.3 ± 0.55 |

- **Settings** in the same batches (score against the default, one standard error): nothing reaches 95%.
  `caution` 1.35: +0.4; `block_want` 1.5: -0.7; `upgrade_worth` 2.5 and 4 against the default 1.3: +0.2 and -0.1.
- **A8 against A7** on the same 60 seeds: 7 wins against 8, mean score 39.4 against 38.5. Enemy HP 5% up (`hp_a8`) changes
  little; the bosses are what they were.
- **Arriving hurt at the act 3 boss costs less than the route planner assumes** (the bot as it was, 1,500 runs at A8):
  from 80-90% of Max HP it was won 0.66 times as often as from 90%+, from 70-80% 0.76 times (the planner's curve: 0.53
  and 0.25). Those runs are also the weaker ones, so the true cost is lower still; but halving it in the planner
  (`hp_fear` above) changed nothing.

- **Where the bot stands now** (the after arm above): Slay the Spire 2 at A8 wins Defect 13%, Necrobinder 11%, Ironclad
  9.5%, Silent 8%, Regent 6%; the act 2 boss ends 27% of runs and the act 3 boss 29%. These are lower than round 4's
  because the model is harder than it was where it had been wrong: the bot as it was won 10.7% of runs at A8 on the old
  model and 5.7% on the corrected one (the Silent 16% → 5%, the Defect 14% → 5.5%).

```sh
sim run --character all --runs 300 --seed 50000 --ascension 8 --out base_sts2.jsonl   # the bot as it was
sim prior base_sts2.jsonl --onto src/run/model_cards.json --out C.json                 # (the 25 cards then reset to 0)
sim run --character all --runs 400 --seed 52000 --ascension 8 --vary --alt-cards C.json \
  --only model_table,belt_spare,elite_potions,hp_fear,caution,block_want,upgrade_worth --grid caution=1,1.35 --out var_sts2.jsonl
sim prior var_sts2.jsonl --onto C.json --table 1 --out D.json                                      # (shipped)
sim run --character all --runs 200 --seed 54000 --ascension 8 --out after.jsonl                  # ("before": the bot of 28bddab on this model)
scripts audit/simcards                                                                            # what the model does with each card's text
```

## Round 4 (2026-11-26)

- **The card table now also learns from the runs that play it.** It was built only from runs that did not lean on it,
  so it described cards for a bot that ignores it. `sim prior --onto TABLE` keeps a table and adds what the
  runs that played it (at the game's own `model_lean`) still say of each card: a card whose picks still went with
  deeper runs than the runs that left the same floor alive moves up, one whose picks went with shallower runs moves
  down (the same measure as before, shrunk by 40 picks, no card past ±3). Built from 1,000 runs of the bot as
  it was (seeds 40000-40199) and set against the old table on fresh seeds, each run drawing the table
  and every other setting under test (`--vary --only`, `--alt-cards`): Slay the Spire 2 **+1.9 ± 0.55 floors** (one
  standard error; 99%), every character ahead (the Necrobinder +3.9, Defect +2.5, Regent +2.1, Silent +0.7, Ironclad
  +0.6).
- **The bot before and after**, 200 runs a character on seeds nothing was chosen on (44000 and 45000), settings fixed.
  Two tables were tried: **A**, the old table plus what all 2,015 runs that played it say (403 a character),
  and **B**, a second pass: the table above plus what the 985 runs that played *it* say (197 a character).

| | Slay the Spire 2, A7 (1,000 pairs) |
|---|---|
| **B, shipped** (`run/model_cards.json`) | **+2.6 ± 0.95 floors** (95%); wins 10.5% → 16.4% |
| A | +2.1 ± 0.9; wins 13.9% |
| B against A | +0.6 ± 1.0 |

  B is ahead of A, though not by a clear margin; both are well ahead of the old table. With B every
  character but the Silent goes further (the Necrobinder +3.8, Defect +3.7, Ironclad +3.4, Regent
  +2.6, each ± 1.9-2.3; the Silent -0.4), and every boss from act 2 on falls more often: the Knowledge Demon 48% →
  62%, the Kaiser Crab 68% → 77%, the Insatiable 69% → 76%, the Test Subject 25% → 34%, the Aeonglass 28% → 34%, the
  Queen 21% → 26%. What moved most (old → new rating shift, before `model_lean`): the Silent's Afterimage +1.2 → +3.0 and
  Untouchable +0.5 → -1.1, the Defect's Scrape +0.7 → +3.0 and Adaptive Strike +0.6 → -1.6, the Ironclad's Fiend Fire
  +0.1 → +2.5 and Drum of Battle +0.1 → -2.4, the Necrobinder's Undeath +1.0 → +3.0 and Snap +1.1 → -1.9, the Regent's
  Knockout Blow +1.2 → +3.0 and Reflect +0.8 → -1.1. The old table's own rule stands: correct it again when the model or the bot's card play changes.

- **Two act 3 monsters of Slay the Spire 2 were harder in the model than in the game** (`src/sim/content/sts2/foes.rs`).
  The Owl Magistrate's Soar ("Receives 50% less attack damage until it lands", Spire Codex) lasted the rest of the
  fight once Judicial Flight had raised it; it now ends with Verdict, the swoop that follows. A new Axebot that
  replaces a killed one (Stock) kept the old one's Strength (Boot Up gives 3 a time) and debuffs; it now starts
  afresh. On the bot as it was (1,000 runs before and after the fix, other seeds), an Owl fight went from 26% of Max
  HP to 20% (the Ironclad lost 12 of 31, then 5 of 31), an Axebot fight from 30% to 22%.
- **Tried and dropped** (each a `--vary` setting, then removed):

| Rule | StS2 A7 (2,000) |
|---|---|
| Upgrades lean to the cards the table rates: its shift added to a card's worth at the smith (`model_upgrade`) | -0.9 ± 0.55 |
| Card removal does the same for cards beyond the starter deck (`model_removal`) | 0.0 ± 0.55 |

- **Settings** in the same batches (score against the default, one standard error; `*` 95%): nothing moves.
  `debuff_worth` 3 is 1.3 ± 0.7 behind 1: the defaults stand.

| Setting | StS2 A7 |
|---|---|
| `caution` 0.75 / 1.35 (against 1) | -0.3 / +0.2 |
| `block_want` 1.5 (against 0) | +0.4 |
| `debuff_worth` 2 / 3 (against 1) | -0.8 / -1.3 |
| `upgrade_worth` 2.5 / 4 (against 1.3) | -1.0 / 0.0 |
| `punch` 2.7 (against 0.9) | -0.5 |
| `attack_room` (99 against 3) | -0.2 |
| `elite_worth` (0.8 / 6 against 2.5) | -0.3 / -0.2 |

- **Where the bot stands now** (the shipped table, the corrected model; 1,000 runs of Slay the Spire 2 at A7): wins Defect 22%, Silent 21.5%, Ironclad 17.5%, Necrobinder 16%, Regent 5%;
  runs end at the act 2 boss 25% of the time (was 32%) and at the act 3 boss 36% (was 32%): **the act 3 bosses are
  now the wall** (the Queen beaten 26%, Test Subject 34%, Aeonglass 34%), and the Regent the weakest character (the
  act 3 bosses 6-18%).
- **Potions at bosses** (fights now log the potions drunk and those left, `drunk` and `left`): a lost boss fight almost
  never leaves a potion unused (under 1.5%), but about a quarter of them began with none at all,
  against 7-16% of the boss fights won from act 2 on. Arriving with a potion is a lead worth testing (keeping one
  back on the way, buying one before the boss), not yet a rule.

```sh
sim run --character all --runs 200 --seed 40000 --ascension 7 --out base_sts2.jsonl   # the bot as it was
sim prior base_sts2.jsonl --onto src/run/model_cards.json --out T2.json
sim run --character all --runs 400 --seed 42000 --ascension 7 --vary --alt-cards T2.json \
  --only model_table,model_upgrade,model_removal,upgrade_worth,elite_worth,caution,debuff_worth,punch,block_want,attack_room --out p2_sts2.jsonl
sim prior base_sts2.jsonl p2_sts2.jsonl --onto src/run/model_cards.json --out A.json
sim prior p2_sts2.jsonl --onto T2.json --table 1 --out B.json                                  # (shipped)
sim run --character all --runs 200 --seed 44000 --ascension 7 --out before.jsonl
sim run --character all --runs 200 --seed 44000 --ascension 7 --alt-cards B.json --set model_table=1 --out after.jsonl
```

## Round 3 (2026-11-26)

- **The bot now leans on the model card table twice as hard** (`learn.GAME_DEFAULTS["model_lean"]` 2, was 1). Same seeds (32000-32199, 200 runs a character), settings fixed: **+0.93 ± 0.42 floors** (95%), wins
  8.2% → 9.8%; the Necrobinder +2.6, Ironclad +1.8, Regent +0.7, Silent +0.4, Defect -0.8 (each ± 0.9). The varied
  batch said the same (+1.05 ± 0.72). Lean 3 went back 0.6 ± 0.4 from 2: 2 is the top. The live bot draws
  `model_lean` 0, 1 or 2 (`learn.CHOICES`), and its own runs decide.
- **Four route and rest rules tried and dropped** (each a `--vary` setting, then removed; no effect):

| Rule | StS2 A7 (1,500) |
|---|---|
| Getting past the boss worth 24 to the route planner, not 16 (`BOSS_WORTH`) | -0.4 ± 0.6 |
| A rest site always heals below 65% HP, not 50% | -0.4 ± 0.6 |
| Routes judged 70% by how they go when fights cost 1.7 times the average, not 40% | -0.3 ± 0.6 |
| An act 1 upgrade worth 6 against resting, not 4 (`UPGRADE_EARLY`) | +0.5 ± 0.6 |

- **Also checked, not adopted:** Block-first picks (`block_want` 1.5) with no cap on attacks (`attack_room` 99) on top
  of lean 2: +0.34 ± 0.36 (the Defect and Silent +1.5, the Necrobinder and Regent -0.8). In the varied batch
  `attack_room` 99 was +1.4 ± 0.6 over 3, where three batches of 2026-11-25 had it 0.7-1.3 behind: no clear direction.
  Without the table (`model_lean` 0) runs lose 4.4 ± 0.7 floors, as before.
- **Where the bot stands now** (Slay the Spire 2 at A7, the new defaults, 1,000 runs): wins Silent 13.5%, Defect 11%,
  Ironclad 11%, Necrobinder 8.5%, Regent 5%; bosses beaten: Kaiser Crab 70%, Insatiable 69%, **Knowledge Demon 47%**,
  Test Subject 25%, Aeonglass 26%, **Queen 19%**. The act 2 boss and the act 3 bosses are still where runs end.

```sh
sim run --character all --runs 300 --vary --seed 30000 --ascension 7 --out r3_sts2.jsonl
sim run --character all --runs 200 --seed 32000 --ascension 7 --set model_lean=2 --out lean2.jsonl  # and =1, =3
```

## Batches of 2026-11-25

At the levels the live bot plays, every decision made by the bot's own code. Settings are compared with `--vary`
(each run draws its own value of every setting); the bot before and after the changes on the same seeds without it.

### The short version

- **Ascension 7 is hard on the bot:** 0-5% wins per character in the model (the Ironclad, Silent and Defect 4-5%, the
  Regent and Necrobinder next to none). The act 2 boss ends 33-46% of runs; the **Knowledge Demon** is beaten 27% of
  the time and only 32% even from full HP (the Kaiser Crab and the Insatiable go from about 55% to 65-70% at full HP).
  The act 3 bosses are beaten 9-18%.
- **The bot before and after, on 1,800 seeds none of it was chosen on:** Slay the Spire 2 at A7 **+5.3 ± 0.4 floors**
  (wins 2.6% → 6.6%; every character better, the Defect +7.7, Regent +7.0, Necrobinder +6.3, Silent +3.5, Ironclad
  +2.1; the act 2 bosses beaten 48% → 65% the Kaiser Crab, 34% → 45% the Knowledge Demon, 48% → 66% the Insatiable).
- **Most of it comes from rating cards by what the model runs say of them** (`model_lean`, `src/run/model_cards.json`,
  built by `sim prior`). On seeds the table had not learned from, Slay the Spire 2 runs with it went
  **4.0 floors further** (99%), better for all five characters, and won 6.6% of runs instead of 2.9%.
- **Defaults** (`learn.GAME_DEFAULTS`: played with `--no-tuning` and by the model): `crowd` 0.3 (0.6, the old default,
  was the worst of three in every batch), `attack_room` 3 (0.7-1.3 floors ahead in all three) and `model_lean` 1.
- **The live bot's choices** (`learn.CHOICES`) now offer `model_lean` 0/1 and `punch` 0.9 again (it only ever played 2.7;
  0.9 was 0.2-1.3 floors ahead in all three A7 batches): its own runs decide.
- **Tried and dropped** (no gain, or a loss): act 3 card rewards needing 1.5 or 3 more to be taken (+0.9 on one batch,
  -1.1 and -0.9 on fresh seeds), a lean to AoE cards while the deck has fewer than two (-1.1 floors, 99%),
  a lean to Powers that scale every turn (-0.3), lasting effects counted for 4.5 turns of a boss fight instead of 3
  (+0.2), card removal priced higher at the Merchant (-0.2), damage worth 25% more in boss fights (+0.1).
- **The model now matches the game at A6+:** Slay the Spire 2 runs no longer start at 90% HP, no longer heal after a boss on top of the next Ancient's heal (at A5+ they healed 95% of missing HP, not 80%), and at
  A7 rare cards are half as common.

### What changed

| | Slay the Spire 2, A7 |
|---|---|
| **The bot before and after** (same seeds, no `--vary`, 200 runs a character) | **+5.3 ± 0.4 floors** (99%); wins 2.6% → 6.6% |
| `model_lean` 1 against 0 (round 2: fresh seeds, `--vary`) | **+4.0 ± 0.5 floors** (99%); wins 2.9% → 6.6% |
| Defaults (`learn.GAME_DEFAULTS`) | `crowd` 0.3, `attack_room` 3, `model_lean` 1 |
| Live choices (`learn.CHOICES`) | `model_lean` [0, 1] added; `punch` [0.9, 2.7] (was [2.7]) |

"Before" is the bot as it was, with its defaults (what `--no-tuning` played, and the model's own default); "after" is
the bot now, with its defaults and the card table (seeds 9000-9199 and 10000-10199, which no table or setting
was chosen on). The live bot plays neither exactly: it draws each setting from `learn.CHOICES`.

**The card table.** `sim prior` reads run files and writes, per character, the floors each card's
picks gained over the runs that left the same floor alive (the measure of the card lists below and of
`learn.CardStats`), less the character's average pick, shrunk by 40 picks and capped at ±3 rating points. With
`model_lean` 1 that is added to the card's rating at rewards and on the Merchant's shelf. Slay the Spire 2's was built
from the 3,000 runs of round 1 (seeds 5000-5299) and tested on seeds 7000-7399: every character gained (Necrobinder
+5.5, Defect +5.0, Regent +3.3, Ironclad +3.1, Silent +1.8), and every act 2 boss fell more often (the Knowledge Demon
29% → 38%, the Kaiser Crab 52% → 64%, the Insatiable 54% → 63%). What it says agrees with the A5
batch's card lists below, played on other seeds at another ascension: for the Defect Frost over Glass (Refract,
Glasswork, Hailstorm low; Cold Snap, Ice Lance, Echo Form high), Bone Shards and Death March for the Necrobinder, Gamma
Blast and Shining Strike over Hidden Cache and Child of the Stars for the Regent. The shipped table was rebuilt from
every run that did not lean on it (3,970 runs); it never learns from runs that
used it (`model_lean` is recorded per run). **Rebuild it** when the model or the bot's card play changes, or it
describes a bot that no longer exists.

**Why it may not carry over in full.** Part of the gain may be the table steering away from cards whose strength is
what the model leaves out (events, relic synergies), which would not be a gain in the game. So the live
bot draws `model_lean` 0 or 1 like any other setting, and its own runs decide.

**Settings, three batches of Slay the Spire 2 at A7** (base, round 1 and round 2 with `--vary`; score difference from
a regression on every setting at once, `*` 95%, `**` 99%):

| Setting | Base (1,500) | Round 1 (1,500) | Round 2 (2,000) | Taken |
|---|---|---|---|---|
| `crowd` 0.6 against 0 | -1.4* | -1.3* | -1.5* | 0.3 (0 and 0.3 trade places) |
| `attack_room` 99 against 3 | -1.1* | -1.3* | -0.7 | 3 |
| `punch` 2.7 against 0.9 | -1.3* | -0.8 | -0.2 | 0.9 offered to the live bot again |
| `elite_worth` 6 against 2.5 | -0.1 | +0.5 | -0.4 | unchanged (0.8 is worst) |
| `cards_first` 1 against 0 | +0.6 | +0.9 | -0.6 | unchanged |
| `caution` 1.35 against 1 | -0.7 | -0.5 | +1.0 | unchanged |
| `debuff_worth` 2 against 1 | +0.1 | -0.1 | +1.7** | unchanged |

`caution` 1.35, best at A5, is no better at A7; `debuff_worth` 2 and `weak_want` 0 stand out in one batch only (with
some 20 comparisons a batch, one or two marked cells are chance).

**Tried and dropped** (each a setting in `--vary`, then removed):

| Rule | Effect | |
|---|---|---|
| Act 3 card rewards need 1.5 (or 3) more to be taken | +0.9* on round 1's seeds; -1.1 and -0.9 on fresh ones | the round 1 result was chance |
| +1.5 for an AoE card while the deck holds fewer than two | -1.1** | worse for the Ironclad and Silent above all |
| +1.5 for a Power that pays every turn (Inflame, Demon Form, Footwork, Afterimage, Echo Form) while fewer than two | -0.3 | their ratings already carry it |
| Lasting effects count 4.5 turns of a boss fight, not 3 | +0.2 | |
| Card removal +1.5 at the Merchant | -0.2 | |
| Damage worth 25% more in boss fights | +0.1 | |

### Slay the Spire 2, Ascension 7 (1,500 runs, before the changes)

| Character | Wins | Mean floor | Act 1 boss beaten | Act 2 boss | Act 3 boss | Runs ended by the act 2 boss |
|---|---:|---:|---:|---:|---:|---:|
| Silent | 4.3% | 35.0 | 95% | 60% | 14% | 33% |
| Defect | 4.3% | 33.4 | 92% | 54% | 14% | 35% |
| Ironclad | **5.3%** | 31.3 | 84% | 46% | 26% | 39% |
| Regent | 0.3% | 29.7 | 80% | 33% | 2% | 46% |
| Necrobinder | 0.0% | 27.9 | 76% | 31% | 0% | 40% |

**Where runs end.** The act 1 boss ends 5-8% of the Silent's and Defect's runs and 16-24% of the others' (the
Lagavulin Matriarch beats the Necrobinder 42% of the time, the Waterfall Giant the Ironclad, Regent and Necrobinder about
30%); the act 2 boss 33-46%; act 2's other rooms 11-16%; the act 3 boss 10-28%. Bosses beaten:

| Boss | Silent | Defect | Ironclad | Regent | Necrobinder | All |
|---|---:|---:|---:|---:|---:|---:|
| Kaiser Crab (Crusher + Rocket) | 72% | 63% | 53% | 36% | 45% | 55% |
| Knowledge Demon | 39% | 29% | 35% | 13% | 14% | 27% |
| The Insatiable | 69% | 67% | 48% | 47% | 34% | 54% |
| Aeonglass | 23% | 9% | 20% | 0% | 0% | 14% |
| Queen (+ Torch Head Amalgam) | 11% | 7% | 28% | 0% | 0% | 9% |
| Test Subject | 7% | 35% | 30% | 6% | 0% | 18% |

Arriving HP matters at the Kaiser Crab and the Insatiable (53-56% beaten from 80-99% HP, 65-70% from full) more than at
the Knowledge Demon (27%, 32%): that one is lost on the deck, not the way there.

**Habits.** As at A5, the won runs fought more elites than the runs that lost to the last boss (0.6-2.0 against
0.3-0.5) and, but for the Ironclad's, smithed more (2.9-4.0 against 2.5-2.8).

**Cards** (score over the runs that left the same floor alive, `*` 95%, `**` 99%; picks in brackets):

| Character | Went with deeper runs | Went with shallower runs |
|---|---|---|
| Silent | Noxious Fumes +1.8* (119), Footwork +1.5 (106), Afterimage +1.4 (112), Leg Sweep +1.1 (105) | Deflect -4.2** (47), Fan of Knives -2.2* (49), Echoing Slash -1.6 (89), Flick-Flack -1.4 (141) |
| Defect | Null +2.5* (125), Echo Form +2.0 (68), Glacier +1.3 (119), Cold Snap +1.2 (257) | Refract -5.2** (60), Glasswork -4.4** (49), Hologram -2.7* (44), Focused Strike -1.9** (167), Lightning Rod -1.9* (79) |
| Ironclad | Demon Form +2.8* (77), Fight Me +2.6 (38), Rampage +2.0 (76), Taunt +1.5 (118) | Armaments -3.6** (42), Whirlwind -2.8* (46), Howl from Beyond -2.8* (63), Blood Wall -1.6 (98) |
| Regent | Hegemony +3.3** (35), Shining Strike +3.2** (76), Bulwark +3.1* (50), Big Bang +1.7* (67), Gather Light +1.4** (212) | Hidden Cache -2.6** (91), Crescent Spear -2.4* (71), Child of the Stars -2.2* (54), Heirloom Hammer -2.0* (50) |
| Necrobinder | Death March +4.2** (39), Bone Shards +3.9** (76), Misery +2.1* (53), Grave Warden +1.4** (212) | Pull Aggro -3.9** (38), Severance -3.4** (39), Drain Power -1.8** (151), Capture Spirit -1.9* (54), Lethality -1.7* (81) |

## Earlier: 5,000 runs at Ascension 5

5,000 runs of Slay the Spire 2 at Ascension 5, 1,000 per character (2026-11-25, before the A6+ corrections to the model
above). Their short version:

- **Slay the Spire 2:** play more carefully (`caution` 1.35: HP lost weighs 35% more in the combat planner; it helps
  every character) and rate cards by the bot's own table more than other players' ratings (`crowd` 0-0.3; the Ironclad
  gains most, the Necrobinder nothing). Together with Block-first card picks (`block_want` 1.5) the runs that drew all
  three went **2.7 ± 0.7 floors further and won 8.2% instead of 4.4%**.
- **The game is decided in act 2.** Its boss ends a third or more of all runs: the Knowledge Demon (beaten 34%) above
  all. The act 3 bosses then stop the best characters (beaten 13-21%).
- **The bot's best characters** are the Silent, Ironclad and Defect (6-9% wins). The Regent and Necrobinder beat the act 2 boss 29-35% of the time and the act 3
  boss 4-5%.
- **Changed:** `learn.CHOICES` now also offers `caution` 1.35, `crowd` 0, `debuff_worth` 1 and `block_want` 1.5. The
  live bot keeps a tuning table, so its runs settle on what works.

### Slay the Spire 2, Ascension 5 (5,000 runs)

| Character | Wins | Mean floor | Act 1 boss beaten | Act 2 boss | Act 3 boss | Runs ended by the act 2 boss |
|---|---:|---:|---:|---:|---:|---:|
| Silent | **8.7%** | 35.6 | 93% | 62% | 22% | 32% |
| Ironclad | 6.8% | 31.9 | 82% | 51% | 25% | 35% |
| Defect | 6.1% | 34.6 | 91% | 56% | 17% | 36% |
| Regent | 0.8% | 30.0 | 79% | 35% | 4% | 44% |
| Necrobinder | 0.5% | 28.5 | 80% | 29% | 5% | 44% |

**Where runs end.** Hallway fights, elites and events end few runs (0-3% in act 1, 9-15% in act 2, 5-11% in act 3).
The act 1 boss ends 7-8% of the Silent's and Defect's runs and 18-20% of the others' (the Lagavulin Matriarch and the
Waterfall Giant are the hard ones, beaten 66-92%); the act 2 boss ends 32-44%; the act 3 boss 11-32%. Bosses beaten:

| Boss | Silent | Ironclad | Defect | Regent | Necrobinder |
|---|---:|---:|---:|---:|---:|
| Kaiser Crab (Crusher + Rocket) | 69% | 47% | 70% | 37% | 43% |
| Knowledge Demon | 48% | 41% | 33% | 24% | 20% |
| The Insatiable | 69% | 66% | 64% | 44% | 24% |
| Aeonglass | 22% | 36% | 10% | 7% | 10% |
| Queen (+ Torch Head Amalgam) | 20% | 18% | 10% | 3% | 2% |
| Test Subject | 22% | 24% | 30% | 4% | 0% |

The Knowledge Demon is the hardest act 2 boss for everyone: its three Disintegrations (6, then 13, then 21 damage a
turn) make it a race the slower decks lose. In act 3 each boss punishes something different: the Aeonglass long
fights with many cards played (a Wither every 6 cards, each growing), the Queen everything at once (Chains of Binding,
then 99 turns of Weak, Frail and Vulnerable), the Test Subject Skills (Strength per Skill in its first form) and
slow damage (600 HP over three forms, Intangible every other round in the last).

**Settings** (score over the setting's average, pooled over the five characters; `*` 95%, `**` 99%):

| Setting | Values tried | Best | Effect |
|---|---|---|---|
| `caution` | 0.75 / 1 / 1.35 | 1.35 | -1.0** / +0.2 / +0.8**; 0.75 is the worst (or joint worst) for every character |
| `crowd` | 0 / 0.3 / 0.6 | 0-0.3 | +0.6* / +0.2 / -0.7**; Ironclad +1.9** at 0 |
| `block_want` | 0 / 1.5 | 1.5 | -0.4 / +0.4; for the Regent 1.5 beats 0 by 1.3 (95%) |
| `elite_worth` | 0.8 / 2.5 / 6 | 6 | -0.3 / -0.2 / +0.4 |
| `upgrade_worth` | 1.3 / 2.5 / 4 | 4 | -0.4 / 0.0 / +0.4 |
| `weak_want`, `debuff_worth`, `pickiness` | | 1, 2, 0 | +0.3 each, not significant |
| `punch`, `attack_room`, `free_lean`, `cards_first` | | | 0.2 or less pooled; Defect `punch` 0.9 (+1.6, 95%), Necrobinder `attack_room` 99 (+1.3, 95%) |

The runs that drew both `caution` 1.35 and `crowd` 0 (530 of them) went 1.9 ± 0.5 floors further than the rest and
won 6.6% against 4.3%; with `block_want` 1.5 as well (280 runs), 2.7 ± 0.7 floors and 8.2% against 4.4%. The settings
add up rather than cancel.

**Habits.** Against the runs that got as far and lost to the last boss, the won runs smithed more (3.1-4.1 times
against 2.5-3.1), rested less (3.2-3.8 against 3.8-4.4) and fought a few more elites (0.7-0.8 against 0.5-0.6), for
every character but the Necrobinder (5 wins). That is the same direction as `upgrade_worth` 4 and `elite_worth` 6,
though a healthy run can afford to smith either way.

**Cards** (score over the runs that left the same floor alive, 95% or better; picks in brackets):

| Character | Went with deeper runs | Went with shallower runs |
|---|---|---|
| Silent | Precise Cut +4.0 (76), Afterimage +2.7 (364), Accuracy +1.4 (214), Footwork +1.2 (324), Adrenaline +1.1 (384) | Reflex -2.7 (82), Blur -2.1 (200), Blade of Ink -1.8 (309), Fan of Knives -1.5 (198), Dodge and Roll -1.4 (229) |
| Ironclad | Spite +5.0 (59), Fight Me +4.8 (139), Demon Form +2.7 (251), Inflame +2.6 (320), Mangle +2.4 (97), Impervious +1.8 (305) | Tear Asunder -3.7 (45), Unrelenting -3.7 (46), Bully -3.7 (59), Unmovable -3.4 (125), Pillage -3.3 (60), Aggression -3.2 (105), Colossus -2.6 (111), Dismantle -2.2 (231) |
| Defect | Chill +2.4 (148), Ice Lance +2.0 (194), Echo Form +1.8 (291), Cold Snap +0.8 (833) | Refract -5.3 (173), Hailstorm -3.9 (158), All for One -3.2 (52), Tempest -2.6 (83), Compact -2.6 (154), Glasswork -2.6 (162), Fusion -2.2 (119), Spinner -2.0 (125) |
| Regent | Gamma Blast +2.2 (237), Shining Strike +1.6 (261), Big Bang +1.6 (261), Gather Light +1.1 (680), Celestial Might +1.0 (556), Solar Strike +0.9 (625) | Monarch's Gaze -2.9 (44), Orbit -2.7 (108), Prophesize -2.7 (285), Hidden Cache -2.3 (279), Child of the Stars -2.0 (156), Astral Pulse -1.9 (317), Crescent Spear -1.9 (219), Heavenly Drill -1.7 (112) |
| Necrobinder | Death March +4.9 (121), Danse Macabre +4.8 (48), Bone Shards +3.8 (253), Undeath +1.8 (105), No Escape +1.4 (223), Delay +1.4 (109), Deathbringer +1.0 (345) | Sleight of Flesh -2.1 (201), Pull Aggro -1.9 (143), Flatten -1.7 (219), Capture Spirit -1.6 (182), Squeeze -1.6 (122), Severance -1.4 (132), Veilpiercer -1.4 (230), Lethality -1.3 (245) |

What the lists share: for the Defect, Frost on cards that also attack or cost nothing (Chill, Ice Lance, Cold Snap) over
Glass (Refract, Glasswork, Spinner); for the Ironclad, Strength (Inflame, Demon Form, Fight Me) over Vulnerable
payoffs (Bully, Dismantle, Colossus) and Unmovable; for the Necrobinder, Doom and cheap Block (No Escape, Deathbringer,
Undeath, Danse Macabre) over Osty's attacks and Souls (Flatten, Squeeze, Capture Spirit, Severance); for the Regent,
cheap Star makers and Gamma Blast over Star-cost scaling (Child of the Stars, Crescent Spear) and slow powers (Orbit,
Monarch's Gaze); for the Silent, Powers that pay every turn (Afterimage, Footwork, Accuracy) over one-off Block (Blur,
Dodge and Roll).

## Method

`src/sim/` (see the [README](../../README.md#model-runs)) plays whole runs with every decision made by the bot's own code:
the combat planner (`src/fight/combat.rs`), the map, reward, shop, rest-site, event and selection handlers
(`src/run/strategy.rs`), and the settings `learn.rs` tunes. Only the game is modelled:

| Part | Slay the Spire 2 |
|---|---|
| Cards | 638 cards of v0.111.1 (Spire Codex), keywords included; the Fool's as v0.114.0 has them (the mod's wiki) |
| Effects | what the planner's parser reads, plus handlers for the cards whose text says more (conditions, piles, powers), and Powers read from their own text ("At the start of your turn, ...", "Whenever you play ...") |
| Enemies | 115 monsters with their move state machines (spire-mentor) and A8/A9 numbers, their powers acted out |
| Run | 3 acts, Ancients (heal and a relic choice), map rules, unknown-room odds, rewards, shops and rest sites, boss rewards without relics; the A1-A10 rules (more elites, 80% Ancient heal, less gold, 2 potion slots, Ascender's Bane, dearer removal, half the rares and upgrades, then the monsters' A8-A9 numbers and two act 3 bosses) |
| Simplified | events (a table of typical outcomes, chosen by the bot's event handler), a common subset of relics and potions; no enchantments or quests, the Fool's Tarot cards left out; Dampen, Galvanic, Infested, Possess, Ravenous and Surprise do nothing |

Each run draws its own value of every setting (`--vary`, the values in `sim/__main__.GRID`: the bot's choices and one
on either side), so a setting's effect is the difference between the runs that drew each of its values; a regression
on every setting at once (and the character) sharpens it a little. With 300 runs a character (1,500 in all) a
setting's effect has a standard error of about 0.5 floors pooled. A rule under test is a setting in `GRID` whose
default is today's behaviour, so `sim trace` shows the bot unchanged until it is adopted.

```sh
sim run --character all --runs 300 --vary --seed 5000 --ascension 7 --out sts2.jsonl   # base and round 1
sim prior sts2.jsonl --out src/run/model_cards.json                                   # the card table
sim run --character all --runs 400 --vary --seed 7000 --ascension 7 --out round2.jsonl # fresh seeds
sim run --character all --runs 200 --seed 9000 --ascension 7 --out after.jsonl         # once per version of the bot
sim report sts2.jsonl
```

## How far to trust it

The model is easier than the live game in places (events never ambush, relics and potions are a common subset,
monsters do exactly what their tables say) and harder in others (no Neow swap). So the absolute
win rates are the model's, not the game's; what transfers is the **comparison** between settings and between cards
under the bot's own play, and where in a run the bot loses. A finding is a candidate for `learn.CHOICES` (the live
bot then tests it on real runs), not a fact about the game.

The bosses were checked against the model fights built from the bot's own logs (`scripts/bosses/`, `demonfight.rs`):
the Knowledge Demon matched, and the Test Subject (Strength reset between forms, Multi-Claw growing a hit a round) and
the Aeonglass (Withering Presence, Withers growing with each buff) were corrected to match before these batches. So
were debuffs that enemies put on us (they lasted a turn too few, so Weak 1 from a monster did nothing), and Slay the Spire
2's Plating (it never wore off).

Three cautions when reading the tables:

- **Many comparisons.** The settings table holds about 30 values for each of 4-5 characters: at 95%, a few
  cells are marked by chance alone. The pooled column and settings that point the same way for every character are
  the ones to act on.
- **Extremes of a list.** The card lists are the marked cards among the top and bottom of 60-100 per character; their
  sizes are inflated by being picked as extremes. Cards with many picks are the trustworthy ones.
- **What the model leaves out favours what it models.** A card whose strength is something the model simplifies
  (an event, a relic synergy) looks worse here than it is. That matters most for `crowd`: other
  players' ratings credit effects the model does not have, so its preference for the bot's own table may be too strong.
  It matters as much for the card table (`model_lean`), which is that preference written down card by card: its 4
  floors are the model's, and the live runs, which draw it at 0 or 1, are the test that counts.
