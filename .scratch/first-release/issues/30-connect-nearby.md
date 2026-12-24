# 30: Connect computers nearby

**What to build:** Two people on the same network connect their computers without copying text. Both open "Connect a computer" in Settings, see each other's computer by name, press Connect, compare six digits, and press "They match" on both. The invite stays for computers far apart.

**Blocked by:** The owner's two decisions below

**Status:** needs-info

The screens, the messages, the attacks and the tests are in [the design](../nearby-design.md).

- [ ] The owner decided when a computer becomes visible: after a button "Look for computers" (recommended), or as soon as the card is shown
- [ ] The owner decided whether two existing teams may become one this way (recommended: not in the first version)
- [x] A second reader checked the design for safety before anything is built. Six points must change
- [x] The six points are in the design, and the second reader has seen it again. The three further points from that reading are in too
- [ ] `join` no longer gives this computer a new key while it is in another team, and refuses to unite two teams. If this feature moves behind the first release, this part is built on its own
- [ ] Finding was tried on a real Windows computer before the rest is built, because its firewall is the largest risk
- [ ] Both computers show the same digits, and nothing is shared before both confirmed
- [ ] The limits of the design hold: ten minutes, 20 rows, one comparison, three attempts
- [ ] Where finding fails, the page says what to check and points to the invite
- [ ] Tested by hand as the design lists it
