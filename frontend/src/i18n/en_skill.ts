/** English strings for the tests that tell skill from luck. Merged into `en`. */
export const enSkill = {
  skill: {
    title: "Skill or luck?",
    dsr: "Deflated Sharpe",
    dsrHint: "Probability that the true Sharpe ratio of the best combination is above the best one that luck alone would produce after so many trials. 95% or more is convincing.",
    dsrNone: "Needs at least 2 combinations with a Sharpe ratio and 30 bars.",
    sharpe: "Sharpe of the best",
    luck: "Sharpe by luck",
    luckHint: "Highest annualized Sharpe ratio expected from this many combinations without any skill.",
    trials: "Trials",
    trialsHint: "Combinations tried with a defined Sharpe ratio. The more you try, the easier it is to find a good one by chance.",
    track: "History needed",
    trackHint: "Bars needed for 95% confidence that the Sharpe ratio beats luck. The test used {n} bars.",
    trackNever: "The Sharpe ratio does not beat luck: no history would be enough.",
    trackValue: "{bars} bars · {years} y",
  },
};
