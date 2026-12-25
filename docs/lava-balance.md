# What LOS misses in lava games

**Half the 50:50 lava games have a favourite, and it wins two in three.**

[lavabalance](https://github.com/mabn/lavabalance)'s rating, LOS, calls these games even. Three things it doesn't weigh tell the sides apart, and lavabalance already stores what they need. Using them to pick teams there is a [75-line patch](lava-balance/lava-logit-1.patch). No rating changes.

![Of 1,045 games LOS called 45 to 55%, how often the model's favourite won, by how sure the model was: at 53% it won 49% of 251; at 57% it won 58% of 227; at 62% it won 64% of 187; at 67% it won 63% of 174; at 72% it won 68% of 105; at 79% it won 80% of 101](lava-balance/even-games.svg)

## What each addition buys

| Forecast made from | Winners called in 100 "even" games | 95% range | Better than a coin, all games |
| --- | ---: | ---: | ---: |
| **LOS alone**<br>What the bot uses today: a rating from lava games only | 52 | 50 to 55 | 8% |
| **LOS + OpenSkill**<br>Adds BAR's regular rating, from all maps | 57 | 53 to 60 | 10% |
| **LOS + games this week**<br>Adds how much lava each player played in 7 days | 56 | 53 to 59 | 10% |
| **LOS + both**<br>OpenSkill and games this week | 61 | 58 to 64 | 12% |
| **The model**<br>LOS + both, and a side's three best count more | **61** | **58 to 64** | **13%** |
| **The model + one more idea**<br>Very high ratings count less. No clear gain, left out | 61 | 59 to 64 | 13% |

Every game was forecast from earlier games only. A coin flip calls 50 of 100. Last column: all 1,475 games since the bot began on 4 September, where 0% is saying 50:50 every time and 100% is always certain and right.

## The whole model

```
strength = 0.041  × μ of the three best
         + 0.023  × μ of the other five
         + 0.10   × ln(1 + games in 7 days)
         + 0.0125 × OpenSkill

chance   = 1 / (1 + e^(theirs − ours))
```

Each line is summed over the side's players. μ is LOS's own, newcomer handicap included.

To pick teams, try every split as today, and keep the one whose worst gap is smallest: in LOS, in the three best, in activity with OpenSkill, or in the total. Of the same lobbies since September, this many end up 60:40 or worse:

| Teams picked by | 60:40 or worse |
| --- | ---: |
| lavabalance today | 60% |
| **the model** | **11%** |

Judged by the first table's last three forecasts, whichever is harshest. They weigh the same things the model evens out, so expect less in real games.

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

- No live result. The forecasts were checked on real games; the better teams are judged by forecasts. A test with frozen constants on games after 24 December should finish in late January.
- Parties are not in the public feed, so their effect is not measured.
- lavabalance has no OpenSkill for someone new to lava, so the patch counts them as average.
- modlobby has picked teams this way since 25 December (0.2.35), in 8v8 lava rooms where lavabalance's bot isn't a boss ([its code](../app/src/lib/lava/model.ts)). Those games land in the same feed.

## Replicate it

[lava_logit.py](lava-balance/lava_logit.py) is one Python file that needs only numpy. It downloads the public game feed, refits the constants and prints the numbers in the chart and the first table.

```
python lava_logit.py check   # worked example for testing a port
python lava_logit.py fetch   # about 70 requests, one a second
python lava_logit.py fit games.jsonl --until 2026-12-25
```

<details>
<summary>The fine print</summary>

- Games with a hidden profile can't be scored from the feed, so the script uses 5,234 of 6,846. The full study included them and found the same: 53, 57, 57, 61, 60 and 62 winners in 100, from the top of the table down.
- In log loss the script puts the model 0.031 ahead of LOS since September (95% range 0.017 to 0.045).
- Counting the three best more calls no extra winners, but its percentages are closer to what happens.
- The OpenSkill constant fitted only on games before the bot is 0.0145; only on games since, 0.0140.
- For the 60% and 11%, teams were picked with constants from before September and judged by forecasts fitted after. About six of sixteen players change side.
- The study tried many ideas on one year of games, which is why the frozen test matters.
- The patch is made against lavabalance `ffc1ea7`.

</details>

LOS, the game feed and the balancer are lavabalance's, MIT licensed. Data: 6,846 rated 8v8 games, 1 January to 24 December 2026.
