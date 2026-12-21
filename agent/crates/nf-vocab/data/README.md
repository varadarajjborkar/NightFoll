# common_words_10k.txt

The 10,000 most frequent English words, most frequent first, one per line (lower case letters only, no
contractions, "a" and "i" the only one-letter words). The corrector uses it to keep ordinary words ("know",
"select", "should", "waiting") from being rewritten into vocabulary terms ("Known", "Selected", "Sound",
"Warning").

Provenance: generated on 2026-12-21 with the `wordfreq` Python package 3.1.1 (Robyn Speer; code Apache-2.0,
<https://github.com/rspeer/wordfreq>), `top_n_list("en", 30000)` filtered to `[a-z]+` words, the first 10,000
kept. The wordfreq data is combined from Wikipedia, subtitles, news, books, web text, Twitter and Reddit and is
released under CC BY-SA 4.0 (attribution and share-alike). This file is a derived list of words only (no
counts); attribution is this paragraph, and any redistribution of the file keeps the same licence.

Earlier version (replaced): the first 10,000 lines of `20k.txt` of first20hours/google-10000-english, whose
licence chain goes through the Linguistic Data Consortium.

To regenerate or replace: any one-word-per-line list works.
