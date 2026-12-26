# Places: what is not in the front window

Date: 26 December 2026. Agreed with the project owner before it was built.

## Why

The planner is shown the front window. The Dock, the menu bar, the desktop, notifications,
downloads, other windows and the list of apps were either missing or came from fixed lists.
In a live demo YouTube Music, an app made by a browser, stood in the Dock in plain view:

- `app_open` did not find it, because browsers keep such apps one folder down;
- "open YouTube Music" pressed a link of that name in a covered window;
- "it is in my dock, click on that" was searched in a picture of the editor for 17 seconds.

## What there is now

- `places_look` (executor extra) reads `dock`, `menu_bar`, `desktop`, `windows`, `tabs`,
  `notifications`, `downloads` and `apps`, each live and several at a time. With `names` it is a
  search over all of them. Every item has a ref (`p12`).
- `ui_click` opens such a ref, shows its menu with the right button, and shows all windows of an
  app with `p12:windows`. The safety gate, the captions and the cursor stay as they are.
- `here` is what the user's own pointer rests on and the text they have selected. "Click where my
  mouse is" presses it; a bare "click this" does so only within four seconds of the pointer's last
  move. "Search for this" searches for the selected text. Password fields are never read.
- One list of apps: the usual folders two levels deep, and Spotlight for the rest. The agent asks
  the executor for it and scans folders only when there is no answer.

## Who looks

The planner seldom asks for a list by itself: with a look tool on offer it was used in 1 of 8
requests that needed it (12 requests, one run). With the lists in the prompt it chose the right item
in 4 of 6, but a request about the screen got worse. So the agent looks, and shows little:

1. A request that names a place and a thing in it is done at once (`elsewhere.rs`, `in_a_place`).
   Every word has to be accounted for, else the planner decides.
2. The planner reads one `[elsewhere]` line with at most four items, only when the request says
   their names.
3. A description such as "the Discord icon in the Dock" is looked up before a picture is searched.
   Without a place in it, the picture comes first and the lookup second.
4. "Open X" with an app of exactly that name opens the app, unless the window the user looks at
   has a link of that name.

## Approaches that were weighed

| Way | For | Against |
|---|---|---|
| The planner calls list tools itself | nothing to maintain in code | a 4B model rarely does; one more round trip |
| All lists always in the prompt | simple | longer prompt, worse on plain screen requests |
| The agent looks and shows what fits (chosen) | fast, small prompt, no training | names have to be matched in code |

Training the planner to look by itself stays open for later.

## Tried and left out

Offering tools that only list or edit (`dock_list`, `browser_tab_list`, `app_hide` and the like)
only when the request has a word for them: the prompt kept its size, one case was gained and one
lost over the sets that were run. The planner's tools stay as they were.
