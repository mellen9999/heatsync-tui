#!/usr/bin/env bash
# results.tsv → a table. "pictures" compares the chat area's colours with the same terminal drawing names:
# 300 more pixels of emote ink than the names run means pictures are on screen somewhere (look at the shot
# for where: the number says nothing about lining up).
# usage: table.sh results.tsv
set -eu
awk -F'\t' '
  $3 == "names" && $4 == "none" { base[$1] = $6; sub(/^inks=/, "", base[$1]) }
  { rows[NR] = $0 }
  END {
    print "terminal\tversion\tmode\ttmux\tbytes the app wrote\tpictures (ink px vs names)\tanim px"
    for (i = 1; i <= NR; i++) {
      split(rows[i], f, "\t"); ink = f[6]; sub(/^inks=/, "", ink)
      anim = f[8]; sub(/^anim_px=/, "", anim)
      d = ink - base[f[1]]
      if (f[3] == "names") pic = "- (baseline " ink ")"
      else if (f[3] == "light") pic = "look (white bg: not comparable)"
      else pic = (d >= 300 ? "yes" : "no") " (" (d >= 0 ? "+" : "") d ")"
      print f[1] "\t" f[2] "\t" f[3] "\t" f[4] "\t" f[5] "\t" pic "\t" anim
    }
  }' "$1" | column -t -s "$(printf '\t')"
