# Telegraph

Morse code for VioletOS ([mission #194](https://github.com/Immortal-Protocols/VioletOS/issues/194)). Offline; its only capability is `audio-out`.

- **Key.** A straight key, or iambic paddles (mode B) with the phone's own keyer. What you key is read back as text while you send. Two fingers squeeze the paddles where the phone reports several touches; one finger can rock between them on any phone. Eight dits take back the last word.
- **Send.** Type a message on the system keyboard and hear it, with the character now sounding marked.
- **Learn.** The Koch method: two characters at full speed, and one more each time 18 of the last 20 answers are right. Accuracy is kept for each character. The − and + beside the count choose the number of characters by hand.

Speed runs from 5 to 30 wpm (PARIS standard), pitch from 400 to 1000 Hz.

## How it is built

| File | What it does |
| --- | --- |
| [code.rs](src/code.rs) | The ITU table, text to timed tones, patterns to characters |
| [timing.rs](src/timing.rs) | Dit or dah, letter or word: thresholds that follow the hand |
| [keyer.rs](src/keyer.rs) | The iambic keyer, stepped once per sample |
| [tone.rs](src/tone.rs) | The sine, with 5 ms raised-cosine rises and falls |
| [engine.rs](src/engine.rs) | The audio thread: 20 ms written ahead, every touch placed by its own time |
| [koch.rs](src/koch.rs) | The drill: what to ask, the score, when the next character comes |
| [store.rs](src/store.rs) | `/data/morse/settings` and `/data/morse/progress` |
| [ui.rs](src/ui.rs) | The three pages |

`cargo test -p morse` in [apps](../..) runs the host tests.
