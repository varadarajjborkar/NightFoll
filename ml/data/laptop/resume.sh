#!/bin/bash
# Restart NightFoll fetch units that are not active. Safe to run any time; fetch.py skips finished work.
export XDG_RUNTIME_DIR=/run/user/1000
sleep 20
L=/home/varadaraj/nf/launch_dl.sh
start() { systemctl --user is-active --quiet nf-fetch-$1 || systemd-run --user --unit=nf-fetch-$1 -p Nice=10 $L "$2"; }
start a toolace,hermes_function_calling,when2call,glaive_function_calling_v2,xlam_function_calling_60k,osworld_g,agentnetbench,ui_vision,screenspot_v2,screenspot_pro,screen2ax_task,screen2ax_tree,screen2ax_element,osatlas_macos,agentnet_meta,groundcua
# stopped on purpose (data now packs on Kaggle and Vast): start c videocua,nightwatch_desktop,procua_sft_sample
# stopped on purpose (data now packs on Kaggle and Vast): start d agentnet_images
# stopped on purpose (data now packs on Kaggle and Vast): start e guirilla_task,guirilla_test,uground_8k,uground_box_sample
