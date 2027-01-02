# What LOS misses in lava games

**Nearly half the lopsided lava games could be avoided.**

[lavabalance](https://github.com/mabn/lavabalance)'s rating, LOS, already does most of the work of making teams fair. But in a simulation of real lobbies, 28 of 100 games still have a side with a 70% chance or better. Weighing three more things brings that to 15. lavabalance already stores what they need, and it's a [75-line patch](lava-balance/lava-logit-1.patch). No rating changes.

![100 lava games by how strong the favourite is, with random teams, with LOS and with the model. The numbers are in the table below.](lava-balance/fair-games.svg)

Of 100 games, simulated on real lobbies where every player's true skill is known:

| Teams made by | Stronger side wins | Favourite at 50 to 60% | 60 to 70% | 70 to 80% | 80% or more |
| --- | ---: | ---: | ---: | ---: | ---: |
| Random teams | 81 | 13 | 14 | 16 | 58 |
| LOS, as today | 64 | 39 | 32 | 20 | 8 |
| **With the model** | **61** | **52** | **33** | **13** | **2** |

Perfect teams would put 50 in the first column.

## What LOS misses

In real games LOS calls even, it has already used all it knows. So 50 winners in 100 is its floor there, not its skill, and anything above 50 is something it missed.

| Forecast made from | Winners called in 100 games LOS calls even | 95% range | In 100 games before the bot |
| --- | ---: | ---: | ---: |
| **LOS alone**<br>What the bot uses today: a rating from lava games only | 52 | 50 to 55 | 80 |
| **LOS + OpenSkill**<br>Adds BAR's regular rating, from all maps | 57 | 53 to 60 | 80 |
| **LOS + games this week**<br>Adds how much lava each player played in 7 days | 56 | 53 to 59 | 80 |
| **LOS + both**<br>OpenSkill and games this week | 61 | 58 to 64 | 80 |
| **The model**<br>LOS + both, and a side's three best count more | **61** | **58 to 64** | **80** |
| **The model + one more idea**<br>Very high ratings count less. No clear gain, left out | 61 | 59 to 64 | 80 |

Each game was forecast from earlier games only. The last column shows LOS's real skill: in lobbies from before the bot, which no lava rating had evened out, it calls 80 of 100, and the model does no better. The difference is in the close games, which are the ones a balancer makes.

## The whole model

```
strength = 0.041  × μ of the three best
         + 0.023  × μ of the other five
         + 0.10   × ln(1 + games in 7 days)
         + 0.0125 × OpenSkill

chance   = 1 / (1 + e^(theirs − ours))
```

Each line is summed over the side's players. μ is LOS's own, newcomer handicap included.

To pick teams, try every split as today, and keep the one whose worst gap is smallest: in LOS, in the three best, in activity with OpenSkill, or in the total.

It doesn't help every lobby. Of 100 simulated lobbies, 31 go from worse than 60:40 to better, and 18 go the other way, because nobody knows a player's true skill exactly.

## What it costs lavabalance to maintain

Little: one contained change to how teams are picked, and now and then a look at four numbers. Measured on [a working patch](lava-balance/lava-logit-1.patch), not estimated.

- **Code:** 75 lines in four files, plus 51 of tests. All 680 existing tests pass unchanged.
- **New tables, services or dependencies:** none. No rating changes, so no refold.
- **Running it:** a pick takes 2 ms longer. Looking up a full lobby reads about 250 rows instead of 50, to count this week's games. The index for it exists.
- **Upkeep:** in a simulated year, leaving the four constants alone did as well as refitting them, and constants wrong by a factor of two still beat today's picks. To refit, keep some games on LOS alone: teams evened by the model can't show whether it is right.
- **In chat:** the bot would announce about 52:48 where it now says 50:50, and someone will ask why.
- **Backing out:** drop the count from the lookup, and the balancer picks exactly as today. Lobbies that aren't 8v8 never use it.

## Next to lavabalance's October report

- **Games this week.** The report found this one: the busier side won 59% of "50:50" games. Building it into the rating was tried, and forecasts worse. On top of LOS, it forecasts better.
- **OpenSkill.** The report said no to it as a newcomer's starting rating. This use is another: comparing two sides LOS calls equal. Through October the side with more won 53%, too close to call. In the 636 even games since, 59% (95% range 55% to 63%).
- **Carry or flat team.** The report saw a weak hint. Over the year, a rating point on one of the three best counts almost twice as much as on the other five.

## What isn't known yet

- No live result. The forecasts were checked on real games, but the fairer teams come from a simulation that takes the model's formula as true. A test with frozen constants on games after 24 December should finish in late January.
- Parties are not in the public feed, so their effect is not measured.
- lavabalance has no OpenSkill for someone new to lava, so the patch counts them as average.
- modlobby picked teams this way from 25 December (0.2.35) to 1 January (0.2.47), in 8v8 lava rooms where lavabalance's bot isn't a boss ([its code](../app/src/lib/lava/model.ts)). Those games land in the same feed. It now picks by LOS, as lavabalance does, and shows how even the model's own teams would be beside it until the test is done.

## Replicate it

[lava_logit.py](lava-balance/lava_logit.py) is one Python file that needs only numpy. It downloads the public game feed, refits the constants and prints the numbers in the forecast table.

```
python lava_logit.py check   # worked example for testing a port
python lava_logit.py fetch   # about 70 requests, one a second
python lava_logit.py fit games.jsonl --until 2026-12-25
```

<details>
<summary>The fine print</summary>

- Games with a hidden profile can't be scored from the feed, so the script uses 5,234 of 6,846. The full study included them and found the same: 53, 57, 57, 61, 60 and 62 winners in 100, from the top of the forecast table down.
- In log loss the script puts the model 0.031 ahead of LOS since September (95% range 0.017 to 0.045).
- In 206 of the games LOS called even, the model gave one side 70% or more, and that side won 74%.
- The OpenSkill constant fitted only on games before the bot is 0.0145; only on games since, 0.0140.
- The simulation isn't in the script. It replays real lobbies: 4,509 games as they were played, then 6,000 balanced ones, six times over. True skill is a player's final rating plus noise, drifting a little each game. Results are drawn from the model's formula, and LOS is updated on them by lavabalance's own rules.
- Measured from random teams (0%) to perfect ones (100%), LOS removes 54% of the unfairness and the model 64%.
- The study tried many ideas on one year of games, which is why the frozen test matters.
- The patch is made against lavabalance `ffc1ea7`.

</details>

LOS, the game feed and the balancer are lavabalance's, MIT licensed. Data: 6,846 rated 8v8 games, 1 January to 24 December 2026.
