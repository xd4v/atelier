#!/bin/sh
# OYEZ. terminal banner, direction B reworked. Prints the top of 'oyez --help'.
# Pure text: four characters and spaces. Bone in true colour, otherwise your terminal's own text colour.
cols=$(tput cols 2>/dev/null || echo 80)
if [ "$COLORTERM" = truecolor ] || [ "$COLORTERM" = 24bit ]; then on='\033[38;2;236;232;223m'; else on=''; fi
off='\033[0m'; bold='\033[1m'; rev='\033[7m'
if [ "$TERM" = dumb ]; then printf 'OYEZ. 1.0.0\n'; exit 0; fi
if [ "$cols" -ge 80 ]; then
printf "$on"
cat <<'SLAB'
████████████████████████████████████████████████████████████████████████████████
█████████▀▀      ▀▀███     ████▀    ███             █              █████████████
███████▀            ▀██▄    ██     ████             █              █████████████
██████▀    ▄████▄    ▀██▄        ▄█████    █████████████████      ▄█████████████
██████    ████████    ███▄      ▄██████           ████████▀     ▄███████████████
██████    ████████    █████    ▄███████           ██████▀     ▄█████████████████
██████▄    ▀████▀    ▄█████    ████████    ███████████▀     ▄█████████▀▀████████
███████▄            ▄██████    ████████             █              ██    ▀██████
█████████▄▄      ▄▄████████    ████████             █              ██▄   ███████
████████████████████████████████████████████████████████████████████████████████
SLAB
printf "$off"
printf "${bold}%-75s%s${off}\n" "NEVER LEAVE AN AGENT WAITING." "1.0.0"
elif [ "$cols" -ge 40 ]; then
printf "$on"
cat <<'SLAB'
████████████████████████████████████████
████▀    ▀█▄ ▀█▀ ▄█       █      ███████
███  ▄██▄  █▄   ▄██   ▀▀▀████▀  ▄███████
███  ▀██▀  ██▄  ███   ▄▄▄██▀  ▄█████████
████▄    ▄████  ███       █      ██  ███
████████████████████████████████████████
SLAB
printf "$off"
printf "${bold}NEVER LEAVE AN AGENT WAITING.${off}\n"
else
printf "${rev}${bold} OYEZ. ${off} 1.0.0\n"
fi
printf "Your agents work. You decide.\n\n"
