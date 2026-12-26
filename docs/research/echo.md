# What the computer plays must not be heard as the user

26 December 2026. In a demo without headphones a video was taken for the user: it kept one sentence open for thirty seconds, and two
requests said over it were lost inside.

## What others do
- Apple's voice processing unit cancels echo, but developers report that it lowers and changes the sound of other programs
  (developer.apple.com/forums/thread/733733). Not used: the sound of the user is not to be touched.
- WebRTC's AEC3 is the canceller of browser calls. `sonora` (github.com/dignifiedquire/sonora, BSD-3-Clause) is a port in Rust. Used.
- LocalVQE (github.com/localai-org/LocalVQE, Apache-2.0) is a small neural canceller. Not tried.
- All of them need a copy of what is played. macOS gives one through a process tap (14.2 and later); it changes nothing about the sound.

- A partitioned-block Kalman filter follows the room without being spoiled by a voice over the sound (Kuech, Mabande, Enzner, ICASSP 2014;
  open versions: github.com/ewan-xu/pyaec, github.com/echocatzh/PFDKF). Written anew from the equations. Used.

## What was built
1. `nf-exec-mac --mac-sound` writes the copy with the time of every piece. A new tap is made when the output changes or the old one is dead.
2. `nf-voice/src/echo.rs` joins both streams by their times, follows clocks that run apart, and gives two versions of the microphone:
   one cleaned hard (AEC3), which tells when somebody speaks, and one with only the certain echo taken out (`kalman.rs`), which is read.
3. `nf-voice/src/find_echo.rs` tells whether the microphone hears the computer at all, and how late. If not (headphones), nothing is done.
4. A sentence that is still what the computer said at that moment is dropped (`machine.rs`), as a second line.

## Measured
Real recordings of loudspeaker echo in 40 rooms (Microsoft AEC Challenge, `datasets/real`), a recorded command added to each at four
levels, through the whole listening loop with Parakeet. The settings were chosen on one half; the other half was only judged.

| | without | AEC3 alone, gently and hard | with the Kalman filter |
|---|---|---|---|
| words heard of the video alone, tuned half | 531 | 36 | 34 |
| words heard of the video alone, other half | 402 | 5 | 8 |
| commands right, tuned half, of 80 | 10 | 43 | 54 |
| commands right, other half, of 80 | 14 | 41 | 48 |
| of these with the voice 5 dB louder, other half, of 20 | 6 | 16 | 18 |
| headphones, of 80 | 77 | 74 | 76 |
| headphones that leak a little (-25 dB), of 80, and extra sentences | 6 to 9, 114 to 123 | 77, 0 | 76, 0 |

The canceller without step 3 got 36 of 80 there, against 77 without it:
it looks for an echo that is not there and dents the voice.

## Cost
| | first version | now |
|---|---|---|
| processor, a video on the loudspeaker (one core of eight) | 1.55 % | 0.4 to 0.7 % |
| headphones | 1.30 % | 0.14 % |
| nothing is played | 0.90 % | 0.03 % |
| the voice is held back, a video on the loudspeaker | 33 ms | 6 to 10 ms |
| the converter of the microphone gathers | 21 ms | 1.5 ms |

- One search for the delay instead of three, and it is short, for `find_echo.rs` knows where to look.
- The copy comes from before the loudspeaker. It is put 6 ms ahead of its echo, so no voice waits for it. When
  it is moved, a second canceller learns the room beside the first and takes over after 3 s of sound; without that the video slipped
  through for a second or two (82 extra sentences with a leaking headphone, 0 with it).
- The Neural Engine is no gain for the filter: 8 ms of sound take some 0.03 ms on the processor, less than one call.
  Reading two versions of a sentence there and keeping the surer one gave 101 for 97 of 160. Not built yet.

## Found on the way
The start of a sentence counted its own lead-in as a pause. With a lead-in of half a second a sentence ended at once and lost its first
words (20 of 60 clean commands right); repaired, 52 to 56 of 60. The lead-in is 0.4 s now.

## Not known
- How it does on the user's own Mac, loudspeaker and room: nothing was played there for a test. The program says in its log what it found.
- Sound of other devices in the room (a phone, a television) is not in the copy and stays.
- A voice much quieter than the video (10 dB) is understood in about half of the cases.
- Windows has no such copy yet.
