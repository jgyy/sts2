using System.Collections.Generic;
using System.Linq;
using MegaCrit.Sts2.Core.Saves;

namespace STS2_MCP;

// Since v0.115 a character's wins, losses and streaks live in per-mode stats (CharacterStats.StandardStats, BlitzStats,
// DreadStats) and ProgressState no longer holds run totals. The bot reads the standard game's numbers, as the older
// mod did, and sums them over the characters for the totals.
public static partial class McpMod
{
    /// <summary>The standard game's stats of one character; never null.</summary>
    private static CharacterModeStats StandardOf(CharacterStats c) => c.StandardStats ?? new CharacterModeStats();

    private static IEnumerable<CharacterModeStats> StandardStatsOfAll(ProgressState p) =>
        p.CharacterStats.Values.Select(StandardOf);

    private static int TotalWinsOf(ProgressState p) => StandardStatsOfAll(p).Sum(s => (int)s.TotalWins);

    private static int TotalLossesOf(ProgressState p) => StandardStatsOfAll(p).Sum(s => (int)s.TotalLosses);

    private static int BestWinStreakOf(ProgressState p) => StandardStatsOfAll(p).Select(s => (int)s.BestWinStreak).DefaultIfEmpty(0).Max();

    private static long FastestVictoryOf(ProgressState p) =>
        StandardStatsOfAll(p).Select(s => (long)s.FastestWinTime).Where(t => t > 0).DefaultIfEmpty(0).Min();
}
