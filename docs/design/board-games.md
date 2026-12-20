# Board games and "drag X to Y"

Status: built on ws/board-drag (2026-12-20). Mock and fixture tested; the real-site trial (chess.com, lichess) is a user trial.

## Why

The first live demo failed on "move pawn", "move the horse", "move the rook" and "play the first move": the agent shift-clicked one ref and did not know how to drag. A drag in a game or a sortable list needs three things the plain tools did not give: a point for each end, a drag that games accept (press, rest, small steps, rest, release; a drag that teleports is ignored), and a look at the screen afterwards to know whether it worked.

## The two routes

Both run before the fast path (the fast path would take "play" for media and "move" for windows) and only when the words match a pure parser, so ordinary requests cost nothing.

1. Chess (`nf-board::parse_command`, `agent/board.rs`): "move the pawn forward", "knight to f3", "castle", "play a random move", "play the first move", with the Indian-English names (horse, elephant, camel, minister, raja). It only fires when a chess game is in front: the words say "chess", or the front app or window title does (chess.com, lichess, Chess.app).
2. Generic drag (`nf-screen::parse_drag`): "drag X to Y", "drag and drop X into Y", "move X onto Y", "drop it on Y". Plain "move X to Y" is left to windows and the planner. An amount or direction as the target ("drag the volume slider to 75", "to the end") sends the whole phrase as the description of both ends, the form the grounder was trained on (`docs/design/pointer-grounding.md`). "it" is where the last drag ended.

## Finding the board

`Agent::locate_board`, tried in this order, each result checked by `nf_board::locate::accept`:

1. The last place it was found, if the picture still shows a checkerboard there (no model call).
2. The accessibility tree: an element that is squarish, at least 64 units wide and named "chess" or "board".
3. The grounder: "the top left corner of the chess board" and "the bottom right corner of the chess board", two calls.

`accept` refuses a guess that is not square (ratio 0.8 to 1.25), smaller than 96 pixels, runs off the picture, has squares unlike `board.square_px` when that is set, has no alternating-brightness grid (mean step below 8), or whose grid is not a sharp peak (half a square away it must score under 0.8 of the best). It first snaps the guess onto the real grid by a local search (`vision::refine_rect`), so corners a few pixels off are fine. A refused board is a question ("I could not find the chess board ... bring the game to the front"), never a drag.

## Following the game

`nf_board::Session` keeps the position and the last picture. A game starts only from a picture of the starting position (`initial_counts`: 32 pieces on the outer rows, 32 empty squares in the middle, one misread allowed); mid-game boards cannot be read, so the agent asks the user to start a new game. Each later picture is explained by the legal move(s) that fit the squares that changed (`track::identify`); a take back is a change no legal move explains but an earlier position matches. The orientation (colour at the bottom) comes from `board.orientation`, else the brightness of the two back rows, else white; the side the user plays is `board.side`, else the bottom colour.

## Making a move

`choose` picks the move (explainable score: material, hanging pieces, centre, development, castling) and says it in words. The move is one `ui_drag` from the centre of the start square to the centre of the end square with `hold_ms` (button down on the piece) and `duration_ms` (the executor presses, rests, nudges past the drag threshold, streams intermediate moved events and rests before release: `exec/mac`, commit 46a6749). It goes through the safety gate and the floor like every call.

Then: wait `settle_ms`, capture, ask the session whether the picture shows the move. If not and `click_fallback` is on, two rounds of click on the piece, click on the square (two rounds because a half-made drag can leave the piece selected and the first click then deselects it), each confirmed. If still not, the answer says so; it never claims a move that did not show. After a confirmed move the agent polls for the opponent's reply for `reply_wait_ms` and reads it from the pictures. A promotion is finished by a click on the end square (both sites put the queen there); that step is not verified on a real site yet.

## Generic drag

The two ends become `screen:` refs, resolved like any planner call (`pointer.rs`), then one `ui_drag` with the same pacing. A picture before and after (`Pixels::changed_share`) says whether the screen changed. No change: one retry with a longer hold (400 ms) and a slower move (1200 ms), without asking the grounder again; still no change: the answer says it may not have worked.

## Config (`[board]`, see `agent/config.example.toml`)

`drag`, `chess`, `drag_ms`, `hold_ms`, `settle_ms`, `reply_wait_ms`, `reply_poll_ms`, `click_fallback`, `verify`, `orientation` (auto, white, black), `side`, `square_px`, `locate` (auto, ax, grounder).

## Not done

Undo (the agent will not press take back; it follows when the user does), mid-game start from a position, which promotion piece, drag and drop across displays, curved or multi-point paths, other board games.
