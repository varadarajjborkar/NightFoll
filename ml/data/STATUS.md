# Data status

Measured 2026-12-18 about 20:10 UTC by ml/data/status.py on each host. Training data is now fetched, converted and packed on Kaggle CPU kernels; the laptop keeps the eval sets and the raw downloads it already has. Kaggle scratch is wiped after each kernel; its kept output is listed in the progress file.

### laptop (/home/varadaraj/nightfoll-data)

| dataset | role | state | raw GB | extracted GB | expected download GB |
|---|---|---|---|---|---|
| groundcua | train | downloading | 19.85 | 0.00 | 22.34 |
| agentnet_meta | train | complete | 1.42 | 0.00 | 1.42 |
| agentnet_images | train | downloading | 9.93 | 43.80 | 124.34 |
| osatlas_macos | train | complete | 0.01 | 1.19 | 5.52 |
| screen2ax_task | train | complete | 0.71 | 0.00 | 0.71 |
| screen2ax_tree | train | complete | 0.62 | 0.00 | 0.62 |
| screen2ax_element | train | complete | 0.12 | 0.00 | 0.12 |
| videocua | stage2 | complete | 0.00 | 77.43 | 26.09 |
| procua_sft_sample | stage2 | complete | 0.00 | 0.46 | 0.00 |
| nightwatch_desktop | experimental | complete | 5.12 | 4.92 | 5.12 |
| screenspot_v2 | eval | complete | 0.00 | 1.40 | 1.33 |
| screenspot_pro | eval | complete | 3.38 | 0.00 | 3.38 |
| ui_vision | eval | complete | 0.78 | 0.00 | 0.78 |
| osworld_g | eval | complete | 0.13 | 0.00 | 0.13 |
| agentnetbench | eval | complete | 0.00 | 0.44 | 0.43 |
| toolace | planner | complete | 0.04 | 0.00 | 0.04 |
| hermes_function_calling | planner | complete | 0.07 | 0.00 | 0.07 |
| when2call | planner | complete | 0.06 | 0.00 | 0.06 |
| glaive_function_calling_v2 | planner | complete | 0.27 | 0.00 | 0.27 |
| xlam_function_calling_60k | planner | failed | 0.00 | 0.00 | 0.10 |
| guirilla_task | train | downloading | 9.74 | 0.00 | 0.00 |
| guirilla_test | eval | not started | 0.00 | 0.00 | 0.00 |
| uground_8k | train | not started | 0.00 | 0.00 | 0.00 |
| uground_box_sample | train | not started | 0.00 | 0.00 | 0.00 |
| (x/videocua_frames) | derived | | | 0.91 | |
| (processed) | derived | | | 0.05 | |

Total under data root: 182.8 GB. Filesystem free: 823 GB.
Windows C: free: 510 GB (reserve to keep: 150 GB).

### mac (/Users/you/nightfoll-data)

| dataset | role | state | raw GB | extracted GB | expected download GB |
|---|---|---|---|---|---|
| groundcua_sample | train | complete | 1.15 | 0.00 | 1.15 |
| agentnet_meta | train | complete | 1.42 | 0.00 | 1.42 |
| osatlas_macos | train | complete | 0.01 | 1.19 | 5.52 |
| screen2ax_task | train | complete | 0.71 | 0.24 | 0.71 |
| screen2ax_tree | train | complete | 0.62 | 0.00 | 0.62 |
| screen2ax_element | train | complete | 0.12 | 0.00 | 0.12 |
| procua_sft_sample | stage2 | complete | 0.00 | 0.46 | 0.00 |
| screenspot_v2 | eval | complete | 0.00 | 1.40 | 1.33 |
| screenspot_pro | eval | complete | 3.38 | 0.00 | 3.38 |
| ui_vision | eval | complete | 0.78 | 0.00 | 0.78 |
| osworld_g | eval | complete | 0.13 | 0.00 | 0.13 |
| agentnetbench | eval | complete | 0.00 | 0.44 | 0.43 |
| toolace | planner | complete | 0.04 | 0.00 | 0.04 |
| hermes_function_calling | planner | complete | 0.07 | 0.00 | 0.07 |
| when2call | planner | complete | 0.06 | 0.00 | 0.06 |
| glaive_function_calling_v2 | planner | complete | 0.27 | 0.00 | 0.27 |
| xlam_function_calling_60k | planner | failed | 0.00 | 0.00 | 0.10 |
| guirilla_test | eval | not started | 0.00 | 0.00 | 0.00 |
| (x/videocua_frames) | derived | | | 0.01 | |
| (processed) | derived | | | 0.07 | |

Total under data root: 12.6 GB. Filesystem free: 475 GB.
