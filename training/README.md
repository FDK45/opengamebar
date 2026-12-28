# Loudness model

Rates how loud a voice *sounds*: 0 normal, 1 loud, 2 very loud. The level is not an input, because it mostly depends on the distance to the microphone. Inputs are pitch, the balance between ten frequency bands, both compared with the same person's normal voice, and whether the microphone was overdriven. The model is a network with one small hidden layer, stored in `src/effort_model.json`.

## Data

Trained on an excerpt (2,943 sentences, 110 MB) of [AVID: Aalto Vocal Intensity Database](https://zenodo.org/records/10524873) by P. Alku, M. Kodali, L. Laaksonen and S. R. Kadiri, licence CC BY 4.0: 50 people reading sentences softly, normally, loudly and very loudly. Each sentence is heard through six simulated microphones with random gain, distance, tone, background noise and overdrive. The recordings are not part of this repository.

People are split once and never mixed: 30 for training, 10 to choose settings, 10 for the final test.

## Result for the ten test people

Share of 0.4 to 0.8 second pieces rated above a limit (the default is 1.0):

| Limit | Soft | Normal | Loud | Very loud |
|---|---|---|---|---|
| 0.9 | 1 % | 9 % | 62 % | 91 % |
| 0.9, overdriven | 0 % | 7 % | 57 % | 90 % |
| 1.1 | 0 % | 4 % | 45 % | 83 % |
| 1.1, overdriven | 0 % | 2 % | 40 % | 81 % |

Second check with other recordings ([CREMA-D](https://github.com/CheyneyComputerScience/CREMA-D), 8 people, default limit 1.0, whole sentences): a warning for 6 of 47 normal sentences, 1 of 47 when simulated close to the microphone, and 71 of 96 angry ones. Of 40 noises (typing, vacuum cleaner, wind, whistling, coughing …) only laughter and one breathing recording set it off.

## Behind a wall

The setting *Neighbours behind a wall* corrects the rating by how much of a voice a plain wall lets through: 6 dB less with every doubling of the pitch. For the ten test people at limit 1.0, the third of the loud pieces that goes through best sets it off in 37 instead of 25 % of cases, the third that goes through worst in 70 instead of 82 %. For very loud pieces it is 72 instead of 68 % and 92 instead of 100 %. Normal voices set it off in 8 instead of 5 % of cases. Real walls differ and have not been measured.

Not tested: everyday headsets in long sessions, children, languages other than English.

## Repeat it

```sh
cargo run --release --example effort_features -- <AVID sentences> <noise, 48 kHz WAV> effort.csv
python training/train.py effort.csv src/effort_model.json --test
OPENGAMEBAR_SOUNDS=<folder> cargo test --test real_sounds -- --nocapture
```

The last folder holds `voice/`, `noise/` and `whistle/` as 48 kHz, 16-bit mono WAV; voice files are named like in CREMA-D.
