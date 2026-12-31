# How often the pieces are asked in a game, and how long it takes

From the tour of `bench_tour.script` on round 11c, in base Anomaly. The counts go from the start of the program to its end, so
loading is in them; the seconds are those of the tour. Written after each round's tour.

## Compared (all `_check` switches)

1040 seconds of tour, interface drawn 51500 times (once a frame). Both sides answer every question here, and the clock's own time is in
the numbers, so very short questions look longer than they are. Sorted by the time of both sides together.

| Question | Piece | Asked | C++ ms | C++ us each | Rust ms | Rust us each |
|---|---|---:|---:|---:|---:|---:|
| bones up to the next callback | anim | 41005728 | 47529.0 | 1.159 | 16773.4 | 0.409 |
| lists for a part of the level | choice | 133348811 | 27426.8 | 0.206 | 27676.2 | 0.208 |
| ray query with callbacks (C++ always first) | area | 1786252 | 33572.7 | 18.795 | 16736.0 | 9.369 |
| box around a group | ode | 10620290 | 35020.9 | 3.298 | 10294.4 | 0.969 |
| rain drops | rain | 40363 | 17987.1 | 445.633 | 18882.3 | 467.812 |
| contacts of two shapes | ode | 3180370 | 13903.3 | 4.372 | 14000.8 | 4.402 |
| grass in view | detail | 51498 | 17588.9 | 341.545 | 9318.6 | 180.951 |
| matrices for shaders | constants | 29508872 | 12674.7 | 0.430 | 11615.4 | 0.394 |
| lists of the level (these times are only those of comparing) | lists | 297661 | 9584.3 | 32.199 | 14537.3 | 48.839 |
| textures of a shader | shader_change | 20242211 | 19907.3 | 0.983 | 2581.4 | 0.128 |
| going through a sector | graph | 297661 | 15790.4 | 53.048 | 6355.8 | 21.353 |
| ray pick | area | 4886086 | 13863.1 | 2.837 | 7117.9 | 1.457 |
| object frustum query | spatial | 630289 | 13160.0 | 20.879 | 5782.4 | 9.174 |
| keys of a bone | anim | 136974546 | 8638.5 | 0.063 | 9280.1 | 0.068 |
| changed buffers of a draw | shader_change | 168030804 | 12635.0 | 0.075 | 4762.2 | 0.028 |
| bones for shaders | constants | 4679946 | 7926.4 | 1.694 | 7242.3 | 1.548 |
| object box query | spatial | 3853650 | 8491.0 | 2.203 | 5994.2 | 1.555 |
| read updates | server | 51501 | 10013.4 | 194.431 | 4067.2 | 78.973 |
| ray | cdb | 6023520 | 7628.5 | 1.266 | 3032.4 | 0.503 |
| view: sphere | frustum | 436866425 | 5091.5 | 0.012 | 4863.2 | 0.011 |
| sorting a list | graph | 998767 | 6620.5 | 6.629 | 3138.2 | 3.142 |
| object ray query | spatial | 1606401 | 5964.9 | 3.713 | 3536.1 | 2.201 |
| matrix of a bone | anim | 136974546 | 3736.1 | 0.027 | 5415.6 | 0.040 |
| view: sphere and box | frustum | 125280122 | 4483.8 | 0.036 | 4479.0 | 0.036 |
| pictures | video | 185 | 4062.1 | 21957.375 | 4026.8 | 21766.219 |
| occluders of a frame | hom | 51500 | 4644.7 | 90.189 | 3367.8 | 65.394 |
| sound decoding | snd | 35632 | 7537.6 | 211.541 | 189.5 | 5.318 |
| occlusion of a box | hom | 78277872 | 4775.8 | 0.061 | 2899.8 | 0.037 |
| lists for the parts of a moving thing | moving | 11881708 | 3486.3 | 0.293 | 3909.5 | 0.329 |
| reading | vorbis | 271577 | 4441.4 | 16.354 | 2788.7 | 10.269 |
| bodies and joints of an island | ph | 3670390 | 5981.8 | 1.630 | 1224.6 | 0.334 |
| wind noise | env | 5172070 | 3586.5 | 0.693 | 3614.3 | 0.699 |
| lists of bodies and joints | ode | 11001615 | 3483.5 | 0.317 | 3559.8 | 0.324 |
| view: box | frustum | 146078026 | 3288.0 | 0.023 | 3331.5 | 0.023 |
| lists for a moving thing | choice | 14071853 | 3148.1 | 0.224 | 3260.4 | 0.232 |
| constant buffers of a shader | shader_change | 8744112 | 3549.8 | 0.406 | 2284.4 | 0.261 |
| view: sphere, yes or no | frustum | 179736294 | 2375.4 | 0.013 | 2576.8 | 0.014 |
| quick step | odesolve | 1132157 | 2622.7 | 2.317 | 2247.1 | 1.985 |
| rain | fill | 40362 | 3277.0 | 81.190 | 1416.9 | 35.104 |
| spots of a body | living | 3130903 | 3366.3 | 1.075 | 769.1 | 0.246 |
| sound occlusion | snd | 1453322 | 2945.6 | 2.027 | 1152.4 | 0.793 |
| grass | fill | 1946510 | 1837.8 | 0.944 | 1932.0 | 0.993 |
| merging of islands | ph | 6600677 | 1544.8 | 0.234 | 1610.1 | 0.244 |
| sound order | snd | 2240393 | 2462.9 | 1.099 | 607.6 | 0.271 |
| marks in view | wm | 2029593 | 2324.2 | 1.145 | 676.9 | 0.334 |
| every frame | stanim | 1933208 | 2420.9 | 1.252 | 483.3 | 0.250 |
| ray against bones | form | 3302090 | 1703.0 | 0.516 | 1182.2 | 0.358 |
| opening | vorbis | 20770 | 1957.0 | 94.223 | 927.8 | 44.671 |
| pose of a bone | ph | 17398678 | 1739.8 | 0.100 | 1092.9 | 0.063 |
| models | fill | 16664864 | 1508.8 | 0.091 | 1272.8 | 0.076 |
| exact step | odesolve | 43249 | 1538.9 | 35.581 | 1126.8 | 26.055 |
| text | fill | 752203 | 1521.3 | 2.022 | 960.3 | 1.277 |
| whether plans still hold | choices | 2159550 | 2087.4 | 0.967 | 321.2 | 0.149 |
| values of shaders by name | made_pictures | 10709041 | 1833.4 | 0.171 | 571.4 | 0.053 |
| light of a tree | model | 69202844 | 1166.3 | 0.017 | 1184.5 | 0.017 |
| sound files | snd | 70251 | 1290.0 | 18.362 | 1035.4 | 14.739 |
| sorted queues of moving things (these times are only those of comparing) | moving | 450852 | 1093.9 | 2.426 | 1188.1 | 2.635 |
| scheduled updates | scheduler | 51503 | 1658.2 | 32.196 | 561.4 | 10.901 |
| box of a model | anim | 1179245 | 1163.3 | 0.986 | 1004.6 | 0.852 |
| tables of an XML file | lua_xml | 685 | 2046.3 | 2987.304 | 82.7 | 120.673 |
| looking up a file | fs | 2108120 | 1088.0 | 0.516 | 993.9 | 0.471 |
| frustum | cdb | 103224 | 1513.2 | 14.660 | 515.9 | 4.998 |
| heads that turn to the player | orders | 3182073 | 1654.3 | 0.520 | 292.1 | 0.092 |
| sizes left out | texture_files | 3628 | 91.6 | 25.239 | 1850.6 | 510.086 |
| touch update | senses | 552387 | 1094.1 | 1.981 | 650.0 | 1.177 |
| look at the objects in view | senses | 76311 | 1326.5 | 17.383 | 408.0 | 5.346 |
| sun flare | flare | 51500 | 818.8 | 15.900 | 826.0 | 16.039 |
| text of an XML file | lua_xml | 686 | 1528.8 | 2228.566 | 49.8 | 72.643 |
| width | uitext | 2454224 | 769.6 | 0.314 | 768.5 | 0.313 |
| choice of samples | gsnd | 22811 | 1521.1 | 66.682 | 11.5 | 0.506 |
| what is a danger | dangers | 2791539 | 1332.6 | 0.477 | 154.9 | 0.055 |
| ray test with cache | area | 702260 | 843.8 | 1.202 | 556.6 | 0.793 |
| plan of an NPC | nav | 20739 | 1227.7 | 59.196 | 125.3 | 6.041 |
| splashes | rain_draw | 16539997 | 830.5 | 0.050 | 391.7 | 0.024 |
| names of zones | restrict | 150243 | 1121.8 | 7.466 | 74.4 | 0.495 |
| box | cdb | 725230 | 638.1 | 0.880 | 553.6 | 0.763 |
| zone contact | form | 7205815 | 541.0 | 0.075 | 635.2 | 0.088 |
| corners for drawing | wm | 2999551 | 638.8 | 0.213 | 530.7 | 0.177 |
| step of a part | ph | 1160884 | 638.7 | 0.550 | 522.4 | 0.450 |
| finding a state | states | 5723254 | 914.7 | 0.160 | 239.8 | 0.042 |
| vertex at a position | nav | 227389 | 809.4 | 3.559 | 332.0 | 1.460 |
| enemies worth fighting | enemies | 2320105 | 950.6 | 0.410 | 108.3 | 0.047 |
| bones placed | form | 563663 | 485.4 | 0.861 | 557.1 | 0.988 |
| facts | handler | 2628743 | 916.2 | 0.349 | 116.4 | 0.044 |
| smooth path | path | 12900 | 720.2 | 55.827 | 299.8 | 23.240 |
| objects that move | rest | 20269174 | 487.0 | 0.024 | 518.2 | 0.026 |
| speed of a part | ph | 1135302 | 491.0 | 0.432 | 503.5 | 0.443 |
| motor of a joint | ph | 482523 | 600.2 | 1.244 | 355.7 | 0.737 |
| going through memories | enemies | 394515 | 740.8 | 1.878 | 187.3 | 0.475 |
| playing | stanim | 4712875 | 858.2 | 0.182 | 62.6 | 0.013 |
| things NPCs notice | npcitems | 1183285 | 768.5 | 0.649 | 118.7 | 0.100 |
| on the back | handler | 1845725 | 762.7 | 0.413 | 88.8 | 0.048 |
| marks whose time is over | wm | 2029493 | 423.8 | 0.209 | 424.6 | 0.209 |
| moments of a monster | living | 3815398 | 678.0 | 0.178 | 162.9 | 0.043 |
| step of one object | ph | 1355111 | 742.4 | 0.548 | 93.0 | 0.069 |
| stopping a motion | play | 39957 | 431.4 | 10.797 | 382.5 | 9.574 |
| joints of a leg | ikan | 459646 | 444.3 | 0.967 | 326.1 | 0.710 |
| choice of objects to update | objects | 51552 | 458.1 | 8.887 | 304.7 | 5.910 |
| starting a cycle | play | 41051 | 397.2 | 9.677 | 365.4 | 8.900 |
| motions, sounds and particles | orders | 1917144 | 677.5 | 0.353 | 75.0 | 0.039 |
| what NPCs fight with | npcitems | 361138 | 629.2 | 1.742 | 116.0 | 0.321 |
| legs | stanim | 1067479 | 584.8 | 0.548 | 158.7 | 0.149 |
| sphere against level | ph | 771586 | 438.5 | 0.568 | 303.3 | 0.393 |
| next window | uiwnd | 19662990 | 360.0 | 0.018 | 380.4 | 0.019 |
| fading a cycle | play | 40186 | 363.3 | 9.041 | 354.9 | 8.830 |
| weapons and detectors | ratings | 722874 | 597.6 | 0.827 | 114.5 | 0.158 |
| torso | stanim | 1067479 | 593.3 | 0.556 | 116.8 | 0.109 |
| time of a motion | anim | 11143021 | 314.2 | 0.028 | 395.1 | 0.035 |
| box against level | ph | 864663 | 407.8 | 0.472 | 280.0 | 0.324 |
| what to look at next | choices | 1810106 | 510.9 | 0.282 | 176.6 | 0.098 |
| size of a moving thing | graph | 18516316 | 355.2 | 0.019 | 301.1 | 0.016 |
| choice of a level of detail | model | 34113985 | 322.0 | 0.009 | 321.5 | 0.009 |
| mutants of all kinds | mutant | 1324058 | 571.8 | 0.432 | 63.6 | 0.048 |
| cylinder against level | ph | 428904 | 371.2 | 0.866 | 251.8 | 0.587 |
| grass around characters | grass | 1915016 | 309.1 | 0.161 | 305.4 | 0.159 |
| sound updates | snd | 3932093 | 471.2 | 0.120 | 116.9 | 0.030 |
| box | shapes | 2404 | 256.3 | 106.624 | 312.0 | 129.791 |
| allowed place | restrict | 707034 | 183.4 | 0.259 | 384.3 | 0.544 |
| seeing into a sector | seen | 7168728 | 440.2 | 0.061 | 115.9 | 0.016 |
| pixels of a picture | texture_files | 2344 | 544.8 | 232.426 | 0.0 | 0.012 |
| head | stanim | 1822698 | 469.1 | 0.257 | 57.3 | 0.031 |
| shadow map of the sun | sun | 154500 | 351.3 | 2.274 | 163.5 | 1.058 |
| ratings | ratings | 939607 | 368.9 | 0.393 | 126.0 | 0.134 |
| filled memory | core_math | 109526 | 226.4 | 2.067 | 264.2 | 2.412 |
| new dangers | dangers | 974395 | 412.7 | 0.424 | 46.3 | 0.047 |
| another way | avoid | 1551799 | 399.9 | 0.258 | 54.6 | 0.035 |
| cylinder against cylinder | ph | 806665 | 287.9 | 0.357 | 150.8 | 0.187 |
| shooting | sight | 898119 | 369.9 | 0.412 | 65.6 | 0.073 |
| scheduler requests | scheduler | 51500 | 217.2 | 4.218 | 215.4 | 4.183 |
| things that lie around | dangers | 1053632 | 382.5 | 0.363 | 42.6 | 0.040 |
| turning | sight | 2910340 | 266.7 | 0.092 | 157.7 | 0.054 |
| moving the grid and unpacking slots | detail | 51498 | 206.5 | 4.010 | 217.2 | 4.217 |
| shadow map of the rain | sun | 40362 | 272.4 | 6.749 | 142.3 | 3.525 |
| step to climb | ph | 183361 | 201.4 | 1.099 | 206.9 | 1.128 |
| where a foot goes | feet | 440616 | 218.2 | 0.495 | 174.6 | 0.396 |
| drawing a mark on a model | skin | 95685 | 230.0 | 2.404 | 160.8 | 1.680 |
| frame lines | controls | 206714 | 188.5 | 0.912 | 199.4 | 0.964 |
| what is in the way | avoid | 1212322 | 331.7 | 0.274 | 52.8 | 0.044 |
| way on a level | nav | 12787 | 209.6 | 16.390 | 172.3 | 13.471 |
| whole body | stanim | 1067585 | 334.3 | 0.313 | 46.5 | 0.044 |
| an object awake or asleep | ph | 1444999 | 319.6 | 0.221 | 50.4 | 0.035 |
| bending | sight | 1810106 | 205.2 | 0.113 | 162.9 | 0.090 |
| box around a shape | ode | 17872291 | 187.2 | 0.010 | 179.9 | 0.010 |
| ranks and reputations | relations | 15355639 | 209.4 | 0.014 | 156.6 | 0.010 |
| weapon sounds | gsnd | 2740519 | 216.8 | 0.079 | 137.6 | 0.050 |
| border of a zone | restrict | 884 | 263.3 | 297.833 | 89.8 | 101.577 |
| lists of objects in view | senses | 2177784 | 174.7 | 0.080 | 175.6 | 0.081 |
| values of constants | shader_make | 12711720 | 183.5 | 0.014 | 160.8 | 0.013 |
| pose of a body | ode | 1968745 | 170.3 | 0.086 | 170.7 | 0.087 |
| realtime updates | scheduler | 51500 | 166.0 | 3.223 | 168.9 | 3.279 |
| straight way | nav | 884312 | 151.4 | 0.171 | 180.1 | 0.204 |
| name of a motion | play | 459229 | 214.2 | 0.466 | 109.9 | 0.239 |
| matrices of a light | light | 772870 | 185.9 | 0.240 | 132.3 | 0.171 |
| clipping | uiwnd | 4429693 | 170.6 | 0.039 | 140.9 | 0.032 |
| scheduler time | scheduler | 51503 | 158.1 | 3.070 | 153.4 | 2.978 |
| cylinder against sphere | ph | 3223375 | 135.7 | 0.042 | 170.6 | 0.053 |
| playing animations | mdeed | 946011 | 267.0 | 0.282 | 37.9 | 0.040 |
| place of a window | uiwnd | 4951030 | 145.6 | 0.029 | 149.2 | 0.030 |
| light of an object | track | 134453 | 167.3 | 1.244 | 124.4 | 0.926 |
| a direction out of 16 bits | core_math | 16342230 | 147.8 | 0.009 | 138.4 | 0.008 |
| touched things | orders | 443207 | 238.5 | 0.538 | 45.6 | 0.103 |
| squads | mdeed | 933720 | 255.1 | 0.273 | 21.8 | 0.023 |
| state of a button | controls | 627013 | 242.2 | 0.386 | 29.3 | 0.047 |
| tree of an XML file | xml_tree | 687 | 164.8 | 239.938 | 102.3 | 148.896 |
| window under the cursor | uiwnd | 6006410 | 131.8 | 0.022 | 126.0 | 0.021 |
| changes to memories | memory | 1108159 | 118.3 | 0.107 | 137.8 | 0.124 |
| eyes | living | 2454551 | 183.8 | 0.075 | 69.6 | 0.028 |
| places in memories | memory | 2774328 | 125.5 | 0.045 | 124.1 | 0.045 |
| order of parents | objects | 6377745 | 168.8 | 0.026 | 80.1 | 0.013 |
| who controls what | mcontrol | 239139 | 204.8 | 0.857 | 41.8 | 0.175 |
| objects switched | alife | 2534470 | 129.1 | 0.051 | 112.9 | 0.045 |
| motion file | motions | 109 | 123.5 | 1132.709 | 111.7 | 1024.443 |
| place of a shape | ode | 253104 | 116.6 | 0.461 | 112.8 | 0.445 |
| object list changes | objects | 6397291 | 85.5 | 0.013 | 142.3 | 0.022 |
| finding by content | resources | 198879 | 203.2 | 1.022 | 21.1 | 0.106 |
| view from a matrix | frustum | 1300324 | 134.5 | 0.103 | 88.0 | 0.068 |
| animations | mdeed | 357954 | 188.0 | 0.525 | 31.2 | 0.087 |
| enemies, corpses and anomalies | mdeed | 364536 | 180.3 | 0.495 | 33.9 | 0.093 |
| view: clip a polygon | frustum | 3096284 | 110.2 | 0.036 | 103.9 | 0.034 |
| a file that a shader includes | core_math | 13913 | 178.7 | 12.844 | 35.1 | 2.525 |
| sound cache | snd | 89262 | 0.0 | 0.001 | 211.0 | 2.363 |
| stencil | states | 5337468 | 139.9 | 0.026 | 69.6 | 0.013 |
| stages of a path | move | 461517 | 160.5 | 0.348 | 48.5 | 0.105 |
| turned bones | stalker_bones | 3174702 | 123.2 | 0.039 | 84.0 | 0.026 |
| box around a cylinder | ph | 8466942 | 111.5 | 0.013 | 95.5 | 0.011 |
| ray against bounds | form | 5000855 | 92.8 | 0.019 | 107.4 | 0.021 |
| seeing through portals | sector | 297660 | 90.0 | 0.302 | 101.1 | 0.340 |
| meeting something | ph | 5430446 | 96.2 | 0.018 | 94.8 | 0.017 |
| bones of a leg | feet | 1378896 | 112.6 | 0.082 | 76.4 | 0.055 |
| a number in 8 or 16 bits | core_math | 5903150 | 94.6 | 0.016 | 92.3 | 0.016 |
| finding a bone by name | skeleton | 226398 | 103.7 | 0.458 | 80.8 | 0.357 |
| straight path | nav | 108544 | 94.0 | 0.866 | 90.1 | 0.830 |
| packing the vertices of a model | verts | 1107 | 93.2 | 84.161 | 89.6 | 80.963 |
| variables without local | lua_files | 36 | 179.2 | 4978.234 | 1.8 | 50.428 |
| following an enemy | sight | 398703 | 150.8 | 0.378 | 29.5 | 0.074 |
| text of a window | uitext | 7198 | 116.4 | 16.171 | 63.7 | 8.844 |
| updates | inventory | 185809 | 138.2 | 0.744 | 41.1 | 0.221 |
| what friends tell | voices | 87157 | 147.8 | 1.696 | 28.4 | 0.326 |
| translated text | strtable | 250933 | 138.8 | 0.553 | 36.7 | 0.146 |
| predicted place | move | 818529 | 81.2 | 0.099 | 86.7 | 0.106 |
| place of a part | ph | 56006 | 111.5 | 1.990 | 55.8 | 0.996 |
| listing a folder | fs | 3538 | 94.3 | 26.660 | 71.2 | 20.118 |
| finding by name | resources | 420042 | 144.6 | 0.344 | 20.8 | 0.050 |
| blocked cells | obstacle | 2404 | 17.8 | 7.393 | 146.6 | 60.981 |
| step of the world | ph | 115462 | 133.0 | 1.152 | 27.7 | 0.240 |
| auras and lifted things | mdeed | 199605 | 135.3 | 0.678 | 24.0 | 0.120 |
| points of a foot | feet | 1248228 | 71.4 | 0.057 | 87.8 | 0.070 |
| choice of an enemy | enemies | 131505 | 125.8 | 0.957 | 32.3 | 0.246 |
| sector below or above | sector | 1390086 | 67.5 | 0.049 | 84.6 | 0.061 |
| attitudes | relations | 7675413 | 71.1 | 0.009 | 80.0 | 0.010 |
| remembered sounds | gsnd | 646833 | 70.6 | 0.109 | 78.3 | 0.121 |
| weapons NPCs take | npcitems | 267848 | 117.2 | 0.437 | 28.6 | 0.107 |
| making a mark | wm | 2387 | 105.8 | 44.327 | 38.7 | 16.203 |
| how a leg bends | feet | 919614 | 91.1 | 0.099 | 50.5 | 0.055 |
| marks in animations | feet | 2670632 | 91.7 | 0.034 | 45.0 | 0.017 |
| target of a monster | steer | 5477 | 68.4 | 12.492 | 67.5 | 12.327 |
| ball around it | effect | 3200606 | 94.5 | 0.030 | 39.0 | 0.012 |
| blood | living | 233026 | 96.3 | 0.413 | 34.6 | 0.149 |
| burns | living | 230357 | 101.5 | 0.440 | 28.1 | 0.122 |
| turned bones | pose | 619889 | 77.9 | 0.126 | 50.8 | 0.082 |
| shooting | handler | 260379 | 101.6 | 0.390 | 26.0 | 0.100 |
| dangers | memory | 1881108 | 59.7 | 0.032 | 64.6 | 0.034 |
| command | console | 107626 | 71.1 | 0.660 | 49.3 | 0.458 |
| looking | sight | 1773237 | 71.5 | 0.040 | 44.4 | 0.025 |
| effects that are over | particle_lists | 51504 | 55.1 | 1.071 | 58.4 | 1.134 |
| allowed places | steer | 43876 | 55.4 | 1.263 | 58.1 | 1.323 |
| life of particles | rest | 3152238 | 56.9 | 0.018 | 55.0 | 0.017 |
| hearing of NPCs | gsnd | 1655250 | 25.2 | 0.015 | 86.4 | 0.052 |
| beam of a light | light_draw | 239948 | 76.1 | 0.317 | 34.3 | 0.143 |
| restrictors | extras | 1932651 | 47.9 | 0.025 | 61.7 | 0.032 |
| homes | mdeed | 256953 | 95.8 | 0.373 | 13.5 | 0.053 |
| a number out of 8 or 16 bits | core_math | 5903925 | 54.5 | 0.009 | 53.9 | 0.009 |
| too far away | seen | 5170731 | 54.7 | 0.011 | 53.0 | 0.010 |
| pictures | controls | 3420415 | 66.6 | 0.019 | 40.5 | 0.012 |
| surface of a contact | ph | 4777873 | 52.2 | 0.011 | 52.9 | 0.011 |
| places of shadow maps | light | 103000 | 53.0 | 0.514 | 51.6 | 0.501 |
| frame | server | 51510 | 86.8 | 1.684 | 16.5 | 0.320 |
| times and dates | uipda | 51513 | 87.6 | 1.701 | 14.8 | 0.287 |
| walking in smart covers | smartcover | 110507 | 82.2 | 0.744 | 19.3 | 0.175 |
| voice choice | snd | 1417565 | 64.8 | 0.046 | 35.7 | 0.025 |
| covers around | cover | 2158 | 59.6 | 27.620 | 40.9 | 18.957 |
| triangles of the bones of a model | verts | 1107 | 62.0 | 56.011 | 36.7 | 33.184 |
| ground under a foot | feet | 1828826 | 60.1 | 0.033 | 35.5 | 0.019 |
| push of a part | ph | 83292 | 50.7 | 0.609 | 43.2 | 0.519 |
| packets | playernet | 206004 | 65.4 | 0.317 | 28.4 | 0.138 |
| update rounds | alife | 6970 | 46.7 | 6.705 | 46.4 | 6.663 |
| triangles of a bone | skeleton | 21575 | 71.5 | 3.314 | 19.6 | 0.906 |
| settings | states | 316361 | 45.4 | 0.144 | 45.1 | 0.143 |
| ways of NPCs | doors | 1823979 | 44.2 | 0.024 | 43.9 | 0.024 |
| sun | light_draw | 154500 | 57.4 | 0.372 | 30.7 | 0.199 |
| ratings of enemies | enemies | 117762 | 75.1 | 0.637 | 12.1 | 0.102 |
| where somebody will be | feet | 485417 | 49.0 | 0.101 | 32.8 | 0.067 |
| bars | uihud | 1636564 | 42.8 | 0.026 | 38.9 | 0.024 |
| lifted objects | mutant | 213562 | 67.5 | 0.316 | 13.7 | 0.064 |
| enemies from the squad | enemies | 129653 | 65.6 | 0.506 | 14.7 | 0.113 |
| corners | effects | 360500 | 61.7 | 0.171 | 17.9 | 0.050 |
| color of a light | light_draw | 756037 | 42.6 | 0.056 | 36.4 | 0.048 |
| aim | mount | 185147 | 42.2 | 0.228 | 35.4 | 0.191 |
| shift of the body | feet | 1303318 | 42.4 | 0.033 | 33.6 | 0.026 |
| hands | hud | 206008 | 43.5 | 0.211 | 32.5 | 0.158 |
| files of pictures | made_pictures | 437663 | 40.1 | 0.092 | 33.7 | 0.077 |
| pose of a part | ph | 470313 | 58.7 | 0.125 | 14.5 | 0.031 |
| triangles: same corner | collector | 199491 | 46.9 | 0.235 | 25.7 | 0.129 |
| animated colour | lanim | 375632 | 53.8 | 0.143 | 18.5 | 0.049 |
| along the path | move | 790302 | 33.1 | 0.042 | 38.0 | 0.048 |
| time of a step | step | 3626220 | 32.6 | 0.009 | 36.6 | 0.010 |
| arms | hud | 309018 | 34.8 | 0.113 | 33.3 | 0.108 |
| sphere or capsule against sphere | ode | 1174940 | 30.7 | 0.026 | 37.3 | 0.032 |
| kind of texture | texture_files | 3892 | 33.5 | 8.609 | 34.3 | 8.815 |
| places of pictures | controls | 3411052 | 33.1 | 0.010 | 34.0 | 0.010 |
| hitting a triangle of a bone | skin | 3628 | 37.6 | 10.354 | 29.2 | 8.047 |
| rating a cover | cover | 222260 | 39.3 | 0.177 | 27.4 | 0.123 |
| when to react | voices | 1822764 | 20.1 | 0.011 | 46.4 | 0.025 |
| coming to rest | ph | 616731 | 42.0 | 0.068 | 23.5 | 0.038 |
| health over time | hit | 179595 | 33.8 | 0.188 | 31.5 | 0.175 |
| fighting | stalker | 21543 | 42.7 | 1.982 | 22.0 | 1.020 |
| weights of a blur | effects | 103000 | 42.9 | 0.416 | 20.0 | 0.194 |
| bullets in flight | bullet | 9361 | 39.1 | 4.177 | 22.2 | 2.375 |
| noticing | memory | 590878 | 28.8 | 0.049 | 32.0 | 0.054 |
| whether an object needs new light | track | 978985 | 35.6 | 0.036 | 24.0 | 0.024 |
| steps of values | ratings | 2748823 | 30.4 | 0.011 | 29.1 | 0.011 |
| message | server | 57254 | 45.0 | 0.787 | 12.6 | 0.221 |
| touching something | ph | 921769 | 28.4 | 0.031 | 29.1 | 0.032 |
| distances | zone | 534692 | 31.4 | 0.059 | 26.0 | 0.049 |
| shadow map of a light | light_draw | 492614 | 36.8 | 0.075 | 20.2 | 0.041 |
| limit or motor of a joint | ode | 1198657 | 29.1 | 0.024 | 27.5 | 0.023 |
| turning of a monster | steer | 240521 | 27.7 | 0.115 | 28.9 | 0.120 |
| state of the player | walk | 320669 | 31.0 | 0.097 | 25.4 | 0.079 |
| view: one more plane | frustum | 1291813 | 33.7 | 0.026 | 22.5 | 0.017 |
| question whether a light is seen | light_vis | 772870 | 30.9 | 0.040 | 24.6 | 0.032 |
| samplers for another filter | states | 2060000 | 29.5 | 0.014 | 25.2 | 0.012 |
| how loud a sound is | level | 2306361 | 29.7 | 0.013 | 24.7 | 0.011 |
| drawing and hiding | handler | 239011 | 47.8 | 0.200 | 6.3 | 0.026 |
| anomalies | evaluators | 112984 | 36.8 | 0.326 | 16.4 | 0.146 |
| contacts of bodies | extras | 1700100 | 28.3 | 0.017 | 23.9 | 0.014 |
| sun and its reflections | fill | 61744 | 30.1 | 0.487 | 21.9 | 0.354 |
| camera matrices | camera | 104968 | 28.8 | 0.274 | 23.1 | 0.220 |
| where a mark on a model goes | skin | 295 | 25.7 | 87.187 | 25.7 | 87.002 |
| pace of a stalker | steer | 151590 | 24.2 | 0.159 | 26.8 | 0.177 |
| size of a shadow map | light | 244854 | 24.7 | 0.101 | 25.9 | 0.106 |
| newest memory | memory | 221478 | 23.2 | 0.105 | 26.3 | 0.119 |
| cells that are seen | uigrid | 62434 | 26.9 | 0.431 | 22.4 | 0.358 |
| which file | texture_files | 3967 | 24.3 | 6.126 | 24.2 | 6.101 |
| materials of level.cform | cform | 2 | 37.0 | 18481.785 | 11.2 | 5580.861 |
| model bounds followed | form | 617455 | 27.7 | 0.045 | 20.4 | 0.033 |
| a time in the statistics | core_math | 2626653 | 24.1 | 0.009 | 23.3 | 0.009 |
| one of many | stanim | 224304 | 39.7 | 0.177 | 7.6 | 0.034 |
| who collides | ph | 2309683 | 24.2 | 0.010 | 23.1 | 0.010 |
| time to date | date | 260072 | 31.0 | 0.119 | 15.7 | 0.060 |
| bending of the grass | grass | 51502 | 23.2 | 0.451 | 23.0 | 0.447 |
| changes of quests | tasks | 51384 | 34.1 | 0.665 | 12.0 | 0.234 |
| voices of NPCs | gsnd | 470271 | 22.6 | 0.048 | 23.1 | 0.049 |
| answer whether a light is seen | light_vis | 398703 | 24.7 | 0.062 | 20.9 | 0.053 |
| choosing | mstate | 33334 | 28.7 | 0.861 | 16.9 | 0.508 |
| places in the picture | light_draw | 826178 | 30.4 | 0.037 | 15.1 | 0.018 |
| impressions on NPCs | memory | 506258 | 22.6 | 0.045 | 22.5 | 0.044 |
| choose | profiles | 420 | 30.1 | 71.756 | 13.9 | 32.984 |
| weather mix | env | 51500 | 23.9 | 0.464 | 19.8 | 0.384 |
| way over some terrain | nav | 989 | 23.7 | 24.011 | 19.9 | 20.089 |
| warmth | object | 1697403 | 22.1 | 0.013 | 21.1 | 0.012 |
| a foot on the ground | feet | 174175 | 23.4 | 0.135 | 19.4 | 0.111 |
| stepper of an island | ph | 1239323 | 19.8 | 0.016 | 21.9 | 0.018 |
| place in a zone | restrict | 286497 | 18.0 | 0.063 | 23.3 | 0.081 |
| register | spawning | 53915 | 36.1 | 0.670 | 4.5 | 0.084 |
| field of view | senses | 76433 | 32.4 | 0.424 | 7.4 | 0.096 |
| place | aim | 249114 | 30.4 | 0.122 | 8.9 | 0.036 |
| feet on the ground | ragdoll | 1875536 | 22.0 | 0.012 | 16.6 | 0.009 |
| places of items | hud | 197312 | 19.3 | 0.098 | 18.8 | 0.095 |
| sound streaming | snd | 109700 | 30.2 | 0.275 | 7.8 | 0.071 |
| enemies | evaluators | 60143 | 28.6 | 0.475 | 8.8 | 0.146 |
| hiding and showing bones | skeleton | 21705 | 18.9 | 0.871 | 18.3 | 0.843 |
| relations and corpses | living | 817690 | 29.8 | 0.036 | 6.8 | 0.008 |
| how far NPCs see | memory | 444326 | 15.9 | 0.036 | 20.6 | 0.046 |
| borders | limits | 87944 | 29.3 | 0.333 | 6.9 | 0.079 |
| what somebody knows | dialogs | 869735 | 18.3 | 0.021 | 17.7 | 0.020 |
| marks of a motion | motions | 846674 | 20.2 | 0.024 | 15.0 | 0.018 |
| picture of a tree | graph | 131114 | 17.8 | 0.136 | 17.4 | 0.132 |
| music | gsnd | 51450 | 6.5 | 0.127 | 27.7 | 0.538 |
| crows | creatures | 50137 | 20.1 | 0.400 | 14.1 | 0.281 |
| animation clock | hud | 354050 | 17.4 | 0.049 | 16.3 | 0.046 |
| where mutants want to go | mutant_paths | 108797 | 27.2 | 0.250 | 6.4 | 0.059 |
| place | attach | 180942 | 17.9 | 0.099 | 15.7 | 0.087 |
| aim | hud | 84315 | 16.5 | 0.196 | 17.0 | 0.202 |
| directions of cameras | cams | 52484 | 19.0 | 0.362 | 14.2 | 0.271 |
| difference of two poses | ph | 46588 | 18.0 | 0.386 | 15.0 | 0.322 |
| which animation | mcontrol | 391541 | 18.9 | 0.048 | 13.9 | 0.035 |
| strength of a group | evaluators | 32643 | 20.5 | 0.628 | 11.9 | 0.366 |
| how stiff a body is | ragdoll | 1990345 | 15.9 | 0.008 | 16.4 | 0.008 |
| height of the head | cams | 93072 | 19.3 | 0.207 | 12.4 | 0.133 |
| heights of a path | nav | 12900 | 20.7 | 1.604 | 10.9 | 0.845 |
| one step | move | 789997 | 16.7 | 0.021 | 14.6 | 0.019 |
| sound priorities | snd | 1403320 | 12.5 | 0.009 | 18.7 | 0.013 |
| camera | camera | 157447 | 19.7 | 0.125 | 11.1 | 0.070 |
| zones | uihud | 1076124 | 18.3 | 0.017 | 12.3 | 0.011 |
| nearest reachable vertex | nav | 258 | 22.9 | 88.808 | 7.7 | 29.996 |
| steps to a place | ph | 374221 | 14.0 | 0.037 | 16.5 | 0.044 |
| forces | ph | 183361 | 17.6 | 0.096 | 12.5 | 0.068 |
| triangles of a mark on a model | skin | 1177 | 16.0 | 13.568 | 13.9 | 11.769 |
| the way along a path | drive | 52015 | 16.4 | 0.315 | 13.3 | 0.257 |
| place of a led object | follow | 282260 | 14.7 | 0.052 | 14.8 | 0.052 |
| bleeding | hit | 230248 | 10.5 | 0.046 | 18.6 | 0.081 |
| goals | handler | 41775 | 18.8 | 0.450 | 9.5 | 0.228 |
| short vector | ode | 797233 | 14.7 | 0.018 | 13.6 | 0.017 |
| lights | controls | 24515 | 23.9 | 0.974 | 4.2 | 0.172 |
| zones and effects of a hit | actorcond | 865688 | 13.2 | 0.015 | 14.8 | 0.017 |
| dangerous places | squad | 129132 | 16.2 | 0.125 | 10.5 | 0.081 |
| whether their paths are over | mutant_paths | 38720 | 20.7 | 0.534 | 5.7 | 0.148 |
| fading of a light | light | 1016439 | 13.6 | 0.013 | 12.4 | 0.012 |
| keys that are down | input | 51508 | 12.4 | 0.242 | 13.4 | 0.259 |
| turning of the player | walk | 139596 | 14.8 | 0.106 | 10.7 | 0.077 |
| starting | mstate | 35289 | 18.5 | 0.523 | 6.6 | 0.188 |
| other things | mdeed | 38033 | 19.8 | 0.520 | 5.2 | 0.136 |
| point or direction of a body | ode | 578707 | 11.0 | 0.019 | 13.8 | 0.024 |
| light of an object, smoothly | track | 1055743 | 14.3 | 0.014 | 10.4 | 0.010 |
| noises | mfight | 442353 | 13.5 | 0.030 | 11.1 | 0.025 |
| search of a monster | steer | 168192 | 11.6 | 0.069 | 13.0 | 0.077 |
| hints | edits | 81730 | 21.4 | 0.261 | 3.2 | 0.039 |
| managers | groups | 139236 | 18.1 | 0.130 | 6.3 | 0.045 |
| covers that stalkers hold | choices | 16120 | 19.5 | 1.210 | 4.9 | 0.301 |
| near enough | step | 1423320 | 10.8 | 0.008 | 13.5 | 0.009 |
| wind | start | 51504 | 13.1 | 0.254 | 11.2 | 0.217 |
| control and jumps | ph | 183361 | 16.1 | 0.088 | 7.7 | 0.042 |
| speed of a joint | ode | 208989 | 13.7 | 0.065 | 10.1 | 0.048 |
| reading bones | skeleton | 573 | 13.7 | 23.979 | 10.1 | 17.550 |
| enemies | mfight | 259013 | 13.7 | 0.053 | 10.0 | 0.039 |
| turning | leftovers | 394335 | 11.6 | 0.030 | 11.9 | 0.030 |
| engine | car | 362463 | 13.7 | 0.038 | 9.8 | 0.027 |
| time | leftovers | 492962 | 13.3 | 0.027 | 10.1 | 0.020 |
| is redundant | spawning | 70536 | 19.9 | 0.282 | 3.1 | 0.043 |
| damage by a body | ph | 680301 | 11.6 | 0.017 | 10.8 | 0.016 |
| object masks | bus | 51503 | 13.0 | 0.252 | 9.4 | 0.182 |
| loading level.ai | nav | 2 | 9.9 | 4944.626 | 12.4 | 6201.501 |
| squads | alife | 180889 | 10.8 | 0.060 | 11.3 | 0.062 |
| points | aim | 118527 | 13.2 | 0.112 | 8.7 | 0.074 |
| a chunk | read | 722716 | 9.3 | 0.013 | 12.5 | 0.017 |
| motion value | motion | 114372 | 15.6 | 0.136 | 5.8 | 0.050 |
| animation of the torso | pose | 46532 | 10.3 | 0.222 | 11.0 | 0.237 |
| timing of lightning | thunder | 51500 | 13.0 | 0.252 | 8.2 | 0.160 |
| level sounds | gsnd | 219816 | 8.9 | 0.041 | 12.0 | 0.054 |
| angle of a joint | ode | 180421 | 10.8 | 0.060 | 9.9 | 0.055 |
| items to pick up | player | 298638 | 11.0 | 0.037 | 9.6 | 0.032 |
| speed of turning | cams | 46536 | 12.1 | 0.261 | 8.3 | 0.179 |
| recoil over time | weapon | 365198 | 10.3 | 0.028 | 9.7 | 0.027 |
| cylinder against box | ph | 57913 | 10.1 | 0.175 | 9.6 | 0.165 |
| matrices between pictures | light_pass | 51500 | 13.0 | 0.252 | 6.4 | 0.125 |
| lists of spaces | ode | 11130 | 9.6 | 0.866 | 9.8 | 0.882 |
| travellers | travel | 40419 | 17.7 | 0.439 | 1.2 | 0.030 |
| hitting a bone | skin | 116 | 9.3 | 80.197 | 8.9 | 76.539 |
| weather modifiers | env | 51500 | 8.7 | 0.169 | 9.5 | 0.185 |
| icons | uihud | 380144 | 10.2 | 0.027 | 7.9 | 0.021 |
| choice of weather | env | 103006 | 9.1 | 0.089 | 8.7 | 0.084 |
| a direction in 16 bits | core_math | 412890 | 12.1 | 0.029 | 5.6 | 0.014 |
| what fits | inventory | 20928 | 14.9 | 0.711 | 2.8 | 0.132 |
| state | rocket | 946821 | 8.0 | 0.008 | 9.6 | 0.010 |
| touched object deleted | senses | 925053 | 8.6 | 0.009 | 9.0 | 0.010 |
| color of a button | controls | 627013 | 9.3 | 0.015 | 7.9 | 0.013 |
| speed of an animation | mcontrol | 216525 | 10.7 | 0.049 | 6.5 | 0.030 |
| what the keys ask for | walk | 94145 | 10.5 | 0.112 | 6.7 | 0.071 |
| hints | controls | 54020 | 13.1 | 0.242 | 4.1 | 0.077 |
| nearest game vertex | nav | 3896 | 9.7 | 2.481 | 7.5 | 1.914 |
| bones used by a model | verts | 1107 | 13.6 | 12.320 | 3.5 | 3.119 |
| frames | controls | 1443 | 8.1 | 5.593 | 8.9 | 6.163 |
| place of a body | ph | 647661 | 9.1 | 0.014 | 7.8 | 0.012 |
| places and times | mfight | 544831 | 9.8 | 0.018 | 7.1 | 0.013 |
| dangers | evaluators | 20182 | 12.7 | 0.630 | 4.1 | 0.206 |
| force limit | ph | 266653 | 8.4 | 0.032 | 8.2 | 0.031 |
| bobbing of the camera | bob | 52477 | 8.7 | 0.167 | 7.8 | 0.148 |
| view for the rain | light_pass | 40362 | 13.2 | 0.328 | 3.1 | 0.077 |
| places | alife | 141419 | 8.0 | 0.056 | 8.2 | 0.058 |
| sun position | env | 51500 | 8.2 | 0.160 | 8.0 | 0.155 |
| way ahead | steer | 108174 | 8.2 | 0.076 | 7.9 | 0.073 |
| speed of the player | walk | 91379 | 8.8 | 0.096 | 7.3 | 0.079 |
| seeking | vorbis | 27 | 10.5 | 390.504 | 5.6 | 207.415 |
| list of a light | light_vis | 694250 | 9.4 | 0.014 | 6.4 | 0.009 |
| hands that follow the camera | camfx | 122926 | 10.5 | 0.086 | 5.2 | 0.042 |
| places on the map | object | 345870 | 9.6 | 0.028 | 5.7 | 0.016 |
| light behind the fog | light_vis | 554095 | 8.0 | 0.014 | 6.9 | 0.012 |
| resistance of the air | ph | 554910 | 6.7 | 0.012 | 8.1 | 0.015 |
| speed limit | ph | 184694 | 7.7 | 0.042 | 6.7 | 0.036 |
| what is regained | player | 433896 | 9.7 | 0.022 | 4.6 | 0.011 |
| noise and double sight | effects | 103000 | 10.5 | 0.102 | 3.6 | 0.035 |
| triangles: neighbours | collector | 2389 | 7.0 | 2.916 | 6.9 | 2.909 |
| cells | uiitems | 641984 | 7.1 | 0.011 | 6.8 | 0.011 |
| animation of the legs | pose | 46532 | 9.0 | 0.193 | 4.8 | 0.102 |
| death | object | 248107 | 7.8 | 0.032 | 5.9 | 0.024 |
| times of a frame | time | 51503 | 7.0 | 0.135 | 6.7 | 0.130 |
| finding a texture | controls | 22538 | 11.6 | 0.512 | 2.1 | 0.094 |
| sky and clouds | effects | 51500 | 6.7 | 0.131 | 6.9 | 0.134 |
| lights near the eye | light_draw | 550037 | 8.2 | 0.015 | 5.3 | 0.010 |
| focus | start | 52145 | 6.6 | 0.126 | 6.7 | 0.129 |
| what breaks | ph | 17087 | 11.4 | 0.666 | 1.9 | 0.111 |
| neighbour in a direction | nav | 49784 | 7.3 | 0.147 | 5.9 | 0.119 |
| text for Discord | shell | 2013 | 5.6 | 2.780 | 7.5 | 3.742 |
| rotation between two steps | ph | 177444 | 6.5 | 0.037 | 6.5 | 0.036 |
| wind | env | 51500 | 7.9 | 0.153 | 5.1 | 0.099 |
| load all | spawning | 2 | 10.9 | 5451.746 | 2.1 | 1063.792 |
| warning lights | uihud | 169389 | 10.3 | 0.061 | 2.6 | 0.015 |
| speed of a body | ph | 571910 | 7.3 | 0.013 | 5.5 | 0.010 |
| reloading | handler | 39748 | 10.0 | 0.252 | 2.8 | 0.071 |
| lamps | things | 327568 | 7.8 | 0.024 | 4.9 | 0.015 |
| colors | aim | 249114 | 9.0 | 0.036 | 3.6 | 0.014 |
| attacking on the run | mstate | 4308 | 8.4 | 1.944 | 4.0 | 0.926 |
| light of a torch | optics | 174924 | 5.6 | 0.032 | 6.7 | 0.038 |
| spread | weapon | 171970 | 5.9 | 0.034 | 6.3 | 0.036 |
| box against box | ode | 25247 | 4.6 | 0.183 | 7.6 | 0.302 |
| marks of hits | uihud | 63824 | 8.2 | 0.128 | 3.9 | 0.061 |
| acting | mstate | 8221 | 8.2 | 0.999 | 3.9 | 0.479 |
| sounds around | start | 103078 | 7.0 | 0.068 | 4.8 | 0.046 |
| cover | nav | 238584 | 5.9 | 0.025 | 5.8 | 0.024 |
| step of one body | odesolve | 99033 | 7.1 | 0.072 | 4.5 | 0.046 |
| who takes which enemy | squad | 2692 | 8.6 | 3.200 | 3.0 | 1.116 |
| shapes of the camera | ph | 48398 | 5.5 | 0.114 | 6.0 | 0.125 |
| active slot | inventory | 19903 | 8.4 | 0.421 | 3.1 | 0.157 |
| strength of the rain | rain_draw | 40362 | 7.8 | 0.193 | 3.6 | 0.088 |
| memories of a squad | memory | 38929 | 6.0 | 0.154 | 5.4 | 0.138 |
| ground of a contact | ph | 720280 | 5.6 | 0.008 | 5.8 | 0.008 |
| gears | car | 535939 | 6.1 | 0.011 | 5.3 | 0.010 |
| artefacts and clothes | actorcond | 34851 | 4.8 | 0.137 | 6.6 | 0.190 |
| end of a step | ph | 184694 | 6.2 | 0.033 | 5.0 | 0.027 |
| intros | start | 103016 | 6.4 | 0.062 | 4.8 | 0.047 |
| aiming | playernet | 250433 | 6.2 | 0.025 | 4.9 | 0.020 |
| the sun | light | 51500 | 5.9 | 0.115 | 5.0 | 0.097 |
| thresholds | actorcond | 232431 | 4.3 | 0.018 | 6.6 | 0.029 |
| statistics | rest | 154509 | 8.9 | 0.057 | 1.9 | 0.012 |
| weapons | evaluators | 21557 | 7.2 | 0.335 | 3.3 | 0.152 |
| object lookups | objects | 3369 | 5.2 | 1.547 | 5.2 | 1.537 |
| slots of version 3 | detail | 2 | 8.6 | 4305.374 | 1.7 | 863.592 |
| size of a list | uilist | 224424 | 4.7 | 0.021 | 5.5 | 0.025 |
| dangerous places | dangers | 224341 | 2.3 | 0.010 | 7.7 | 0.034 |
| grenades | evaluators | 10767 | 6.9 | 0.638 | 2.9 | 0.265 |
| position between two steps | ph | 342288 | 5.0 | 0.015 | 4.7 | 0.014 |
| devices in the hand | hands | 86466 | 3.1 | 0.036 | 6.5 | 0.075 |
| groups | urges | 14329 | 6.3 | 0.436 | 3.3 | 0.227 |
| what the player can do | walk | 140786 | 5.2 | 0.037 | 4.3 | 0.030 |
| sphere against box | ode | 87502 | 3.5 | 0.040 | 5.9 | 0.067 |
| names in a list | resources | 12826 | 5.3 | 0.417 | 4.1 | 0.320 |
| joint set up between parts | ph | 1056 | 8.2 | 7.794 | 1.1 | 1.083 |
| rain | light_draw | 40362 | 7.4 | 0.183 | 1.8 | 0.046 |
| names | aim | 118527 | 5.4 | 0.045 | 3.8 | 0.032 |
| rectangles for lights | light_pass | 132224 | 5.4 | 0.041 | 3.7 | 0.028 |
| start of attacks | mdeed | 12821 | 7.5 | 0.585 | 1.6 | 0.127 |
| distance to a wall | hud | 211910 | 6.1 | 0.029 | 2.9 | 0.014 |
| movement | effects | 51500 | 6.6 | 0.129 | 2.4 | 0.047 |
| steps of the sun | light_pass | 154500 | 4.9 | 0.031 | 4.0 | 0.026 |
| wind | model | 50799 | 4.8 | 0.094 | 4.1 | 0.081 |
| when an object needs new light | track | 57695 | 6.6 | 0.114 | 2.0 | 0.035 |
| whether the sun shines | light_pass | 51500 | 4.1 | 0.080 | 4.4 | 0.085 |
| weights | inventory | 24913 | 6.3 | 0.253 | 2.2 | 0.089 |
| shader of a light | light_pass | 310089 | 4.9 | 0.016 | 3.5 | 0.011 |
| what a key does | keys | 110260 | 5.1 | 0.046 | 3.2 | 0.029 |
| travelling | alife | 44032 | 4.5 | 0.101 | 3.8 | 0.086 |
| wheels | car | 429998 | 4.0 | 0.009 | 4.0 | 0.009 |
| sound of rain | rain | 91862 | 4.8 | 0.052 | 3.2 | 0.035 |
| what they begin and go on with | mutant_paths | 17645 | 6.1 | 0.347 | 1.9 | 0.107 |
| hands and weapon | playernet | 102434 | 5.4 | 0.053 | 2.4 | 0.023 |
| sounds | player | 139596 | 4.4 | 0.032 | 3.3 | 0.023 |
| squads | mfight | 16969 | 3.8 | 0.223 | 3.9 | 0.227 |
| start of a step | ph | 184681 | 4.4 | 0.024 | 3.2 | 0.017 |
| space a light reaches | light | 129355 | 3.4 | 0.026 | 4.0 | 0.031 |
| date to time | date | 55636 | 5.3 | 0.096 | 2.1 | 0.038 |
| sector of the camera | sector | 26010 | 2.9 | 0.110 | 4.5 | 0.174 |
| parts left to draw | skeleton | 8613 | 3.0 | 0.347 | 4.4 | 0.508 |
| another way to go | ph | 46555 | 4.8 | 0.103 | 2.5 | 0.054 |
| animated object | paths | 20838 | 3.7 | 0.176 | 3.4 | 0.164 |
| materials and noise | made_pictures | 3 | 4.8 | 1604.831 | 2.3 | 757.323 |
| game clocks | time | 51509 | 5.2 | 0.100 | 1.7 | 0.033 |
| tables | evaluators | 14213 | 5.9 | 0.412 | 1.0 | 0.070 |
| value | console | 3667 | 3.6 | 0.980 | 3.3 | 0.908 |
| sound at a random place | level | 51500 | 4.3 | 0.084 | 2.5 | 0.048 |
| listener | snd | 51503 | 2.4 | 0.047 | 4.3 | 0.084 |
| time of day | client | 102886 | 4.8 | 0.046 | 1.8 | 0.017 |
| screen size | uiwnd | 160524 | 3.6 | 0.023 | 2.8 | 0.017 |
| sound settings | snd | 82166 | 4.4 | 0.053 | 2.0 | 0.024 |
| steps of a frame | ph | 51500 | 1.5 | 0.030 | 4.9 | 0.095 |
| cover points of a level | cover | 2 | 3.2 | 1596.996 | 3.2 | 1597.452 |
| looking | playernet | 84977 | 3.3 | 0.039 | 3.0 | 0.036 |
| items that are seen | uilist | 55403 | 2.8 | 0.051 | 3.4 | 0.061 |
| time passed | hit | 230356 | 2.5 | 0.011 | 3.6 | 0.016 |
| colors of the weather | effects | 103000 | 4.0 | 0.039 | 2.1 | 0.021 |
| steps of the zoom | optics | 41097 | 2.6 | 0.064 | 3.5 | 0.086 |
| crosshair | leftovers | 82190 | 3.8 | 0.046 | 2.2 | 0.027 |
| what faces the sun | light_draw | 51500 | 3.7 | 0.071 | 2.3 | 0.044 |
| animations for what a mutant does | beasts | 57447 | 1.5 | 0.026 | 4.4 | 0.076 |
| condition bar | uigrid | 178380 | 2.9 | 0.016 | 2.9 | 0.016 |
| layers | hud | 104265 | 3.3 | 0.031 | 2.5 | 0.024 |
| one order after the other | orders | 7176 | 4.8 | 0.662 | 1.0 | 0.145 |
| speed limit | ph | 138172 | 3.4 | 0.025 | 2.3 | 0.017 |
| protection | item | 325166 | 2.6 | 0.008 | 3.0 | 0.009 |
| beams far away | light_pass | 239948 | 3.0 | 0.013 | 2.6 | 0.011 |
| ends | stanim | 7432 | 4.5 | 0.605 | 1.0 | 0.139 |
| starting an effect | play | 212 | 2.9 | 13.759 | 2.6 | 12.381 |
| place of a control | uixml | 30669 | 3.2 | 0.103 | 2.2 | 0.072 |
| ending | mstate | 4879 | 3.7 | 0.767 | 1.7 | 0.344 |
| what a fall costs | drive | 115556 | 2.4 | 0.021 | 2.9 | 0.025 |
| tables | handler | 9957 | 4.5 | 0.453 | 0.8 | 0.076 |
| auras | mability | 84136 | 2.8 | 0.033 | 2.3 | 0.028 |
| description of a texture (.thm) | texture | 7132 | 3.9 | 0.544 | 1.2 | 0.162 |
| gravity | zone | 54053 | 2.2 | 0.041 | 2.8 | 0.052 |
| closing a cycle | play | 257 | 2.5 | 9.881 | 2.4 | 9.274 |
| way out of a border | restrict | 24 | 3.1 | 129.502 | 1.8 | 75.451 |
| picture of a sequence | texture_files | 93742 | 2.6 | 0.028 | 2.2 | 0.024 |
| brightness and bloom | effects | 103000 | 2.8 | 0.027 | 2.0 | 0.019 |
| speed of a monster | steer | 93227 | 2.4 | 0.026 | 2.4 | 0.026 |
| food | item | 164675 | 1.8 | 0.011 | 2.9 | 0.018 |
| event | server | 5307 | 3.4 | 0.645 | 1.3 | 0.240 |
| place | changer | 173769 | 1.9 | 0.011 | 2.7 | 0.016 |
| post-process blending | camera | 17775 | 2.4 | 0.134 | 2.1 | 0.116 |
| ending as told | mstate | 6413 | 3.5 | 0.550 | 1.0 | 0.154 |
| orders for monsters | orders | 14407 | 3.3 | 0.226 | 1.1 | 0.075 |
| jumps | mdeed | 6231 | 3.4 | 0.551 | 1.0 | 0.165 |
| cover from view | sight | 1768 | 3.5 | 1.979 | 0.9 | 0.488 |
| hits | player | 46681 | 2.3 | 0.049 | 1.9 | 0.040 |
| place | class_list | 197743 | 2.4 | 0.012 | 1.7 | 0.008 |
| picture | uixml | 13889 | 2.0 | 0.146 | 2.1 | 0.148 |
| the class with a name | core_math | 196051 | 2.3 | 0.012 | 1.7 | 0.008 |
| free covers | squad | 71885 | 2.0 | 0.028 | 2.0 | 0.027 |
| corpses and hits | mfight | 65459 | 3.1 | 0.047 | 0.9 | 0.014 |
| moves | inventory | 8573 | 3.2 | 0.371 | 0.8 | 0.097 |
| morale | mfight | 44838 | 3.0 | 0.066 | 0.9 | 0.019 |
| destroy entity | server | 6975 | 3.4 | 0.490 | 0.5 | 0.065 |
| how far somebody reaches | drive | 23427 | 3.0 | 0.127 | 0.7 | 0.030 |
| length of a path | move | 9615 | 1.9 | 0.201 | 1.8 | 0.189 |
| spawn | server | 3369 | 3.1 | 0.933 | 0.6 | 0.186 |
| points | patrols | 60854 | 0.9 | 0.015 | 2.8 | 0.047 |
| hits | things | 117093 | 1.8 | 0.015 | 1.8 | 0.015 |
| line | console | 5110 | 1.2 | 0.240 | 2.3 | 0.443 |
| home and looking around | mfight | 8476 | 2.6 | 0.307 | 0.8 | 0.100 |
| fracture of a body | ph | 12448 | 1.9 | 0.155 | 1.5 | 0.123 |
| turning | mcontrol | 10994 | 2.5 | 0.226 | 0.9 | 0.081 |
| whether a light is on | controls | 5505 | 3.0 | 0.549 | 0.4 | 0.072 |
| list of textures | controls | 57 | 2.5 | 44.071 | 0.9 | 16.563 |
| the keys of the player | drive | 63541 | 0.8 | 0.013 | 2.5 | 0.039 |
| questions for a key | input | 50342 | 1.7 | 0.034 | 1.5 | 0.030 |
| throw | player | 46532 | 1.8 | 0.038 | 1.4 | 0.031 |
| drop | server | 1774 | 2.5 | 1.399 | 0.7 | 0.413 |
| energy of a collision | ph | 116376 | 1.6 | 0.013 | 1.5 | 0.012 |
| scroll box | uilist | 88893 | 1.6 | 0.018 | 1.5 | 0.017 |
| line breaks | profiles | 3594 | 2.5 | 0.704 | 0.6 | 0.156 |
| pictures of a thing far away | model | 2926 | 2.1 | 0.727 | 1.0 | 0.341 |
| names of shaders | shader_make | 3977 | 2.4 | 0.596 | 0.7 | 0.178 |
| shape of a foot | feet | 322 | 1.7 | 5.296 | 1.4 | 4.443 |
| steering | car | 180381 | 1.5 | 0.008 | 1.5 | 0.008 |
| turn | effect | 19412 | 2.1 | 0.109 | 0.9 | 0.049 |
| beams of the sun | light_pass | 51500 | 1.7 | 0.033 | 1.1 | 0.022 |
| cells | limits | 44296 | 2.0 | 0.045 | 0.8 | 0.018 |
| depth of the sun's parts | light_pass | 40362 | 1.9 | 0.048 | 0.9 | 0.022 |
| bloodsucker | mutant | 6041 | 2.1 | 0.349 | 0.7 | 0.120 |
| what a trader wants | trade | 5907 | 2.3 | 0.388 | 0.5 | 0.085 |
| camera moves | cams | 12894 | 1.3 | 0.104 | 1.4 | 0.109 |
| doing as told | mstate | 6423 | 1.4 | 0.217 | 1.3 | 0.202 |
| light | shooting | 59130 | 1.6 | 0.027 | 1.0 | 0.017 |
| effect of the picture | camfx | 11004 | 1.3 | 0.117 | 1.3 | 0.118 |
| attacking as a dog | mstate | 1167 | 1.9 | 1.650 | 0.7 | 0.559 |
| visibility | player | 51506 | 1.8 | 0.035 | 0.7 | 0.015 |
| paces | mutant | 20013 | 1.3 | 0.065 | 1.2 | 0.058 |
| mesh of a model | model | 7954 | 1.9 | 0.240 | 0.6 | 0.071 |
| prices | trade | 1440 | 2.0 | 1.375 | 0.5 | 0.356 |
| damage by a crash | ph | 116376 | 1.3 | 0.011 | 1.1 | 0.010 |
| rules | hud | 44474 | 1.6 | 0.036 | 0.8 | 0.018 |
| bone | shapes | 25076 | 1.5 | 0.059 | 0.9 | 0.035 |
| ammunition | item | 135286 | 1.2 | 0.009 | 1.1 | 0.008 |
| when it is seen | artefact | 18816 | 1.3 | 0.067 | 1.0 | 0.055 |
| mass of a part | ph | 1254 | 1.7 | 1.335 | 0.6 | 0.501 |
| state | mount | 85220 | 1.0 | 0.011 | 1.2 | 0.014 |
| start of an animation | pose | 41109 | 1.5 | 0.035 | 0.7 | 0.017 |
| burer | mutant | 4813 | 1.5 | 0.313 | 0.7 | 0.137 |
| boosters | actorcond | 8203 | 0.3 | 0.036 | 1.9 | 0.236 |
| paths | patrols | 1264 | 1.9 | 1.496 | 0.3 | 0.264 |
| healing wounds | hit | 25353 | 1.5 | 0.060 | 0.6 | 0.023 |
| springs of a joint | ph | 3756 | 1.1 | 0.285 | 1.0 | 0.273 |
| send new | server | 2712 | 1.8 | 0.670 | 0.3 | 0.108 |
| direction with the most cover | cover | 45 | 1.7 | 38.461 | 0.4 | 8.407 |
| battery | hands | 43233 | 0.7 | 0.016 | 1.4 | 0.032 |
| starts of script files | lua_files | 1014 | 1.4 | 1.403 | 0.7 | 0.669 |
| animated camera | camfx | 5744 | 1.2 | 0.215 | 0.8 | 0.137 |
| ray against a zone | form | 3881 | 0.9 | 0.221 | 1.1 | 0.294 |
| monster gone | spawning | 3292 | 1.8 | 0.561 | 0.2 | 0.051 |
| destroy all | server | 3168 | 1.8 | 0.584 | 0.2 | 0.052 |
| states | zone | 19214 | 1.0 | 0.051 | 0.9 | 0.046 |
| rate of fire and fire modes | weapon | 17237 | 1.0 | 0.059 | 0.9 | 0.053 |
| limits of a joint | ph | 2733 | 0.9 | 0.347 | 1.0 | 0.350 |
| who finishes the wounded | squad | 2724 | 1.3 | 0.478 | 0.6 | 0.207 |
| braking | mcontrol | 14376 | 1.1 | 0.075 | 0.7 | 0.050 |
| mass of shapes | ph | 3238 | 1.5 | 0.450 | 0.3 | 0.091 |
| what to say | voices | 2153 | 1.3 | 0.606 | 0.5 | 0.211 |
| numbers | gunplay | 32335 | 1.3 | 0.040 | 0.4 | 0.013 |
| numbers | uiitems | 31452 | 0.9 | 0.030 | 0.8 | 0.026 |
| motion clock | motion | 20997 | 1.1 | 0.054 | 0.6 | 0.027 |
| way | script_rules | 15920 | 0.6 | 0.037 | 1.1 | 0.067 |
| repair of an island | ph | 3444 | 0.9 | 0.268 | 0.8 | 0.245 |
| scroll position | uilist | 71933 | 1.0 | 0.014 | 0.7 | 0.010 |
| places of items | uilist | 5631 | 0.5 | 0.090 | 1.2 | 0.206 |
| moves of the player | extras | 41778 | 1.0 | 0.025 | 0.6 | 0.014 |
| searches for covers | choices | 4048 | 1.2 | 0.305 | 0.4 | 0.102 |
| motion file | motion | 1521 | 0.8 | 0.494 | 0.8 | 0.542 |
| attach | spawning | 7530 | 1.4 | 0.180 | 0.2 | 0.021 |
| tree | model | 10244 | 0.9 | 0.086 | 0.6 | 0.057 |
| colour | uixml | 9792 | 0.7 | 0.072 | 0.8 | 0.079 |
| limits | profiles | 3594 | 1.4 | 0.402 | 0.1 | 0.030 |
| levels of detail of a model | model | 1841 | 1.4 | 0.763 | 0.1 | 0.047 |
| make item | spawning | 1391 | 1.3 | 0.935 | 0.2 | 0.162 |
| ray query | area | 83 | 0.8 | 9.805 | 0.7 | 8.317 |
| telekinesis | mability | 36665 | 0.8 | 0.023 | 0.6 | 0.018 |
| other numbers | mutant | 20261 | 1.0 | 0.050 | 0.4 | 0.022 |
| trade in the menu | uimenu | 1440 | 1.2 | 0.803 | 0.2 | 0.153 |
| unregister | spawning | 1109 | 1.0 | 0.894 | 0.4 | 0.338 |
| place | effect | 19243 | 0.2 | 0.010 | 1.1 | 0.058 |
| may it jump | mcontrol | 5463 | 0.8 | 0.139 | 0.5 | 0.100 |
| trails | blasts | 3910 | 0.4 | 0.099 | 0.9 | 0.225 |
| mass of a body | ode | 2506 | 0.4 | 0.177 | 0.9 | 0.351 |
| attacking as a chimera | mstate | 416 | 0.8 | 1.968 | 0.5 | 1.226 |
| motions | gunplay | 2756 | 0.4 | 0.156 | 0.8 | 0.284 |
| moments of an animation | mcontrol | 22393 | 0.6 | 0.029 | 0.6 | 0.027 |
| choice of terrains | alife | 5896 | 0.5 | 0.083 | 0.7 | 0.115 |
| game drop | server | 1774 | 1.0 | 0.587 | 0.2 | 0.088 |
| numbers of the weapon | shooting | 1404 | 0.7 | 0.507 | 0.5 | 0.389 |
| defence against aiming | mdeed | 1167 | 1.0 | 0.818 | 0.2 | 0.202 |
| next patrol point | path | 198 | 0.5 | 2.436 | 0.7 | 3.453 |
| tasks | uipda | 19558 | 0.8 | 0.043 | 0.3 | 0.017 |
| resting bones | rest | 17108 | 0.6 | 0.032 | 0.5 | 0.030 |
| launchers and guns on a stand | weapon | 14016 | 0.6 | 0.045 | 0.5 | 0.032 |
| time of a mark on a model | skin | 7543 | 0.9 | 0.126 | 0.2 | 0.024 |
| distances from enemies | choices | 1055 | 0.9 | 0.858 | 0.2 | 0.221 |
| telling | mstate | 915 | 0.8 | 0.897 | 0.3 | 0.347 |
| life | effect | 28301 | 0.2 | 0.009 | 0.8 | 0.027 |
| particles | blasts | 4472 | 0.8 | 0.172 | 0.2 | 0.048 |
| names of models and sounds | client | 2290 | 0.5 | 0.231 | 0.5 | 0.211 |
| shakes of the camera | mutant_paths | 2122 | 0.3 | 0.131 | 0.7 | 0.325 |
| direction of a bullet | weapon | 1616 | 0.5 | 0.286 | 0.5 | 0.296 |
| weather config | env | 1601 | 0.7 | 0.445 | 0.3 | 0.164 |
| grass bent by shots and explosions | grass | 1478 | 0.5 | 0.335 | 0.5 | 0.339 |
| game event | server | 878 | 0.8 | 0.963 | 0.2 | 0.251 |
| reactions to corpses and grenades | squad | 815 | 0.5 | 0.587 | 0.5 | 0.568 |
| messages | client | 13427 | 0.5 | 0.037 | 0.4 | 0.032 |
| money | profiles | 1797 | 0.8 | 0.448 | 0.1 | 0.043 |
| joined areas | obstacle | 1705 | 0.4 | 0.206 | 0.5 | 0.309 |
| sway | hands | 808 | 0.4 | 0.530 | 0.5 | 0.679 |
| damage by the level | ph | 22403 | 0.6 | 0.026 | 0.3 | 0.016 |
| objects inside | zone | 9695 | 0.3 | 0.027 | 0.6 | 0.059 |
| hit | hit | 513 | 0.7 | 1.372 | 0.2 | 0.486 |
| become | profiles | 420 | 0.7 | 1.643 | 0.2 | 0.385 |
| order | server | 4 | 0.7 | 163.024 | 0.2 | 57.604 |
| particles | shooting | 16037 | 0.6 | 0.035 | 0.2 | 0.014 |
| leaning | cams | 931 | 0.5 | 0.566 | 0.3 | 0.269 |
| bones before they move | skeleton | 653 | 0.5 | 0.833 | 0.3 | 0.440 |
| leading | mstate | 639 | 0.6 | 0.968 | 0.2 | 0.379 |
| cursor | uiscreens | 4306 | 0.7 | 0.156 | 0.1 | 0.027 |
| release | spawning | 1109 | 0.7 | 0.657 | 0.1 | 0.103 |
| force on a body | ode | 7045 | 0.3 | 0.042 | 0.4 | 0.054 |
| bar | uixml | 835 | 0.4 | 0.524 | 0.3 | 0.315 |
| entering | mstate | 705 | 0.5 | 0.760 | 0.2 | 0.281 |
| game created | server | 678 | 0.6 | 0.835 | 0.1 | 0.218 |
| members | groups | 654 | 0.6 | 0.933 | 0.1 | 0.224 |
| room for a box | ph | 530 | 0.6 | 1.039 | 0.1 | 0.227 |
| sequences | texture_files | 15 | 0.5 | 35.138 | 0.2 | 11.617 |
| making the grid of slots | detail | 2 | 0.4 | 183.329 | 0.3 | 163.095 |
| flight | drone | 2599 | 0.2 | 0.074 | 0.4 | 0.137 |
| sounds | gunplay | 1961 | 0.4 | 0.180 | 0.2 | 0.120 |
| shares of parts | ph | 4419 | 0.3 | 0.068 | 0.3 | 0.061 |
| mark in the same place | wm | 2293 | 0.3 | 0.145 | 0.3 | 0.133 |
| text of a control | uixml | 2090 | 0.3 | 0.139 | 0.3 | 0.129 |
| detach | spawning | 2049 | 0.5 | 0.248 | 0.1 | 0.063 |
| make online | spawning | 823 | 0.5 | 0.565 | 0.1 | 0.130 |
| game touch | server | 672 | 0.5 | 0.807 | 0.1 | 0.131 |
| pseudogiant | mutant | 661 | 0.5 | 0.698 | 0.1 | 0.207 |
| lights in the menu | uimenu | 267 | 0.5 | 1.927 | 0.1 | 0.516 |
| children online | spawning | 237 | 0.5 | 2.226 | 0.1 | 0.368 |
| mass moved, turned or scaled | ode | 11826 | 0.2 | 0.019 | 0.3 | 0.021 |
| events | client | 11522 | 0.3 | 0.026 | 0.2 | 0.019 |
| choice | blasts | 9556 | 0.2 | 0.023 | 0.3 | 0.028 |
| spawns | client | 6900 | 0.3 | 0.040 | 0.2 | 0.028 |
| sound | step | 6827 | 0.4 | 0.056 | 0.1 | 0.011 |
| waiting objects | client | 6012 | 0.3 | 0.057 | 0.2 | 0.035 |
| places of things | uipda | 5558 | 0.4 | 0.076 | 0.1 | 0.019 |
| light | ride | 4876 | 0.2 | 0.050 | 0.3 | 0.064 |
| description of a picture | texture_files | 3599 | 0.3 | 0.094 | 0.2 | 0.053 |
| place of a hint | uiwnd | 2540 | 0.3 | 0.110 | 0.2 | 0.084 |
| tracers | aim | 2047 | 0.3 | 0.124 | 0.2 | 0.098 |
| names of keys and actions | keys | 1615 | 0.2 | 0.134 | 0.3 | 0.170 |
| shape of a zone | restrict | 1104 | 0.3 | 0.228 | 0.2 | 0.211 |
| supplies | spawning | 890 | 0.4 | 0.469 | 0.1 | 0.078 |
| lists for an icon | choice | 684 | 0.2 | 0.261 | 0.3 | 0.401 |
| vertices around | nav | 543 | 0.3 | 0.521 | 0.2 | 0.359 |
| whether the squad is silent | voices | 429 | 0.4 | 0.960 | 0.1 | 0.259 |
| raised or lowered | hands | 359 | 0.2 | 0.678 | 0.3 | 0.742 |
| searching | stalker | 317 | 0.3 | 1.059 | 0.2 | 0.660 |
| nearest allowed place | restrict | 154 | 0.3 | 2.030 | 0.2 | 1.289 |
| how orders to go are made | orders | 9696 | 0.2 | 0.021 | 0.2 | 0.016 |
| condition | item | 7432 | 0.2 | 0.030 | 0.2 | 0.032 |
| name of a texture | texture | 7168 | 0.2 | 0.024 | 0.2 | 0.022 |
| place | blasts | 6863 | 0.1 | 0.017 | 0.3 | 0.045 |
| wear and jams | weapon | 5812 | 0.2 | 0.041 | 0.2 | 0.030 |
| lines | uiitems | 5218 | 0.3 | 0.065 | 0.1 | 0.023 |
| burning | blasts | 3996 | 0.1 | 0.034 | 0.3 | 0.078 |
| other abilities | mability | 2612 | 0.2 | 0.060 | 0.2 | 0.059 |
| zones | limits | 1052 | 0.3 | 0.253 | 0.1 | 0.106 |
| describing a state | states | 999 | 0.3 | 0.260 | 0.1 | 0.114 |
| grass let go | grass | 747 | 0.2 | 0.235 | 0.2 | 0.232 |
| power, alcohol and hunger over time | actorcond | 448 | 0.3 | 0.779 | 0.1 | 0.282 |
| leaders | groups | 345 | 0.3 | 0.789 | 0.1 | 0.158 |
| destroy | server | 203 | 0.3 | 1.279 | 0.1 | 0.273 |
| sound | mount | 14002 | 0.2 | 0.011 | 0.1 | 0.011 |
| claws | mfight | 6737 | 0.2 | 0.031 | 0.1 | 0.015 |
| sum of masses | ode | 6133 | 0.2 | 0.031 | 0.1 | 0.011 |
| pose of a shape | ph | 5065 | 0.1 | 0.022 | 0.2 | 0.030 |
| shots | shooting | 3232 | 0.2 | 0.053 | 0.1 | 0.021 |
| sums in the menu | uimenu | 2802 | 0.1 | 0.023 | 0.2 | 0.054 |
| time of an effect | anim | 2373 | 0.2 | 0.080 | 0.1 | 0.053 |
| the next animation that leads | follow | 2292 | 0.1 | 0.029 | 0.2 | 0.107 |
| jump of a dog | beasts | 1900 | 0.1 | 0.072 | 0.2 | 0.098 |
| flinching | ragdoll | 1881 | 0.2 | 0.088 | 0.1 | 0.073 |
| hits | mcontrol | 1459 | 0.2 | 0.138 | 0.1 | 0.098 |
| recoil of a shot | weapon | 1453 | 0.2 | 0.110 | 0.1 | 0.100 |
| flight | helicopter | 661 | 0.1 | 0.180 | 0.2 | 0.228 |
| texts | gunplay | 311 | 0.2 | 0.550 | 0.1 | 0.169 |
| living on | stalker | 300 | 0.2 | 0.590 | 0.1 | 0.323 |
| start of a patrol | path | 60 | 0.1 | 2.272 | 0.2 | 2.651 |
| read saved | server | 8 | 0.2 | 18.822 | 0.1 | 8.203 |
| clear | server | 4 | 0.2 | 52.961 | 0.1 | 15.645 |
| send all | server | 2 | 0.2 | 118.018 | 0.1 | 25.168 |
| colour animation file | lanim | 1 | 0.2 | 184.090 | 0.1 | 126.811 |
| constants of shaders | shader_make | 7768 | 0.1 | 0.016 | 0.1 | 0.013 |
| pose of a shape | ph | 5851 | 0.1 | 0.017 | 0.1 | 0.015 |
| extent of a shape | ph | 5691 | 0.1 | 0.011 | 0.1 | 0.010 |
| way of a fast shape | ph | 5271 | 0.1 | 0.015 | 0.1 | 0.018 |
| push | ph | 4387 | 0.1 | 0.032 | 0.1 | 0.013 |
| bone of an object | ph | 4319 | 0.1 | 0.026 | 0.1 | 0.012 |
| joint set up | ode | 3813 | 0.1 | 0.039 | 0.1 | 0.033 |
| mass of a shape | ode | 3684 | 0.1 | 0.020 | 0.1 | 0.029 |
| update times | alife | 3490 | 0.1 | 0.030 | 0.1 | 0.028 |
| size of a frame | controls | 2888 | 0.1 | 0.048 | 0.1 | 0.034 |
| what a hit does | ragdoll | 2764 | 0.1 | 0.031 | 0.1 | 0.033 |
| font | uixml | 2110 | 0.1 | 0.062 | 0.1 | 0.038 |
| a zombie gets up | beasts | 1541 | 0.1 | 0.034 | 0.1 | 0.041 |
| sway of the aim | bob | 1283 | 0.1 | 0.098 | 0.1 | 0.084 |
| text of key bindings | keys | 866 | 0.1 | 0.084 | 0.1 | 0.058 |
| what a phantom does | beasts | 788 | 0.1 | 0.138 | 0.1 | 0.153 |
| flight | throw | 651 | 0.1 | 0.148 | 0.1 | 0.230 |
| zoom and mouse | cams | 645 | 0.1 | 0.143 | 0.1 | 0.142 |
| direction | detector | 528 | 0.1 | 0.131 | 0.1 | 0.205 |
| drop after a fall | camfx | 522 | 0.1 | 0.111 | 0.1 | 0.097 |
| trajectories | throw | 478 | 0.1 | 0.198 | 0.1 | 0.239 |
| time | typing | 473 | 0.1 | 0.146 | 0.1 | 0.106 |
| reactions to attacks, kills and help | relations | 379 | 0.1 | 0.253 | 0.1 | 0.167 |
| room for an item | uigrid | 369 | 0.1 | 0.148 | 0.1 | 0.242 |
| loading screen | made_pictures | 346 | 0.1 | 0.252 | 0.1 | 0.190 |
| fit | icons | 342 | 0.1 | 0.156 | 0.1 | 0.153 |
| direction of a mark on a model | skin | 268 | 0.1 | 0.253 | 0.1 | 0.269 |
| first goals | living | 242 | 0.2 | 0.796 | 0.0 | 0.163 |
| trader supplies | spawning | 207 | 0.2 | 0.872 | 0.0 | 0.178 |
| changes of key bindings | keys | 192 | 0.1 | 0.418 | 0.1 | 0.342 |
| list of levels | shell | 172 | 0.1 | 0.759 | 0.1 | 0.700 |
| dying | stalker | 108 | 0.1 | 1.198 | 0.1 | 0.648 |
| where to wander | move | 44 | 0.1 | 2.163 | 0.1 | 1.952 |
| camera | mount | 4910 | 0.0 | 0.009 | 0.1 | 0.012 |
| fuel | car | 4151 | 0.0 | 0.009 | 0.1 | 0.029 |
| bullet fired | bullet | 1953 | 0.1 | 0.034 | 0.0 | 0.013 |
| a jump | mcontrol | 1788 | 0.1 | 0.053 | 0.0 | 0.022 |
| trade | item | 1506 | 0.0 | 0.013 | 0.1 | 0.040 |
| who tells about hits | shooting | 1460 | 0.1 | 0.092 | 0.0 | 0.015 |
| a thing in the hand | ph | 1267 | 0.1 | 0.040 | 0.0 | 0.014 |
| descriptions of smart covers | smartcover | 1195 | 0.1 | 0.048 | 0.0 | 0.011 |
| the trigger | gunplay | 1134 | 0.1 | 0.065 | 0.0 | 0.021 |
| the way along a path | artefact | 948 | 0.1 | 0.110 | 0.0 | 0.022 |
| offset | attach | 895 | 0.1 | 0.084 | 0.0 | 0.042 |
| running up | mcontrol | 884 | 0.1 | 0.070 | 0.0 | 0.033 |
| looking for quests | tasks | 806 | 0.1 | 0.089 | 0.0 | 0.018 |
| phantoms of a psy dog | beasts | 780 | 0.0 | 0.042 | 0.1 | 0.069 |
| what is in range | detector | 700 | 0.0 | 0.060 | 0.1 | 0.072 |
| hits | object | 694 | 0.1 | 0.130 | 0.0 | 0.035 |
| turning the gun | helicopter | 661 | 0.0 | 0.061 | 0.1 | 0.095 |
| critical wounds | living | 508 | 0.1 | 0.111 | 0.0 | 0.051 |
| fragment | hit | 335 | 0.1 | 0.386 | 0.0 | 0.040 |
| conditions of phrases | dialogs | 303 | 0.1 | 0.271 | 0.0 | 0.043 |
| wounds | sight | 272 | 0.1 | 0.367 | 0.0 | 0.074 |
| influences of monsters and materials | actorcond | 266 | 0.0 | 0.023 | 0.1 | 0.257 |
| meet | profiles | 170 | 0.1 | 0.709 | 0.0 | 0.237 |
| order of breaking | ph | 150 | 0.1 | 0.725 | 0.0 | 0.258 |
| choice of ammunition | weapon | 132 | 0.0 | 0.375 | 0.1 | 0.401 |
| throwing | sight | 126 | 0.1 | 1.039 | 0.0 | 0.253 |
| finding a sampler | states | 123 | 0.1 | 0.465 | 0.0 | 0.069 |
| is active | spawning | 100 | 0.1 | 0.503 | 0.0 | 0.151 |
| children offline | spawning | 95 | 0.1 | 1.111 | 0.0 | 0.263 |
| tell death | spawning | 76 | 0.1 | 0.705 | 0.0 | 0.418 |
| list | uixml | 75 | 0.1 | 0.702 | 0.0 | 0.451 |
| offers of the player | trade | 62 | 0.1 | 1.877 | 0.0 | 0.287 |
| take | server | 46 | 0.1 | 1.508 | 0.0 | 0.198 |
| cells | uixml | 42 | 0.1 | 1.244 | 0.0 | 0.921 |
| sound cache statistics | snd | 82736 | 0.0 | 0.000 | 0.0 | 0.000 |
| axis of a joint | ph | 2723 | 0.0 | 0.013 | 0.0 | 0.009 |
| places | item | 1925 | 0.0 | 0.007 | 0.0 | 0.013 |
| in the hands | item | 1394 | 0.0 | 0.011 | 0.0 | 0.016 |
| borders | controls | 1383 | 0.0 | 0.010 | 0.0 | 0.009 |
| saves | client | 1338 | 0.0 | 0.012 | 0.0 | 0.013 |
| carrying keeps awake | ph | 1280 | 0.0 | 0.030 | 0.0 | 0.034 |
| order of spawns | client | 1198 | 0.0 | 0.034 | 0.0 | 0.029 |
| places in smart covers | smartcover | 1132 | 0.0 | 0.008 | 0.0 | 0.010 |
| zone bounds and boxes | form | 929 | 0.0 | 0.035 | 0.0 | 0.035 |
| addons | gunplay | 922 | 0.0 | 0.033 | 0.0 | 0.015 |
| fights | relations | 918 | 0.0 | 0.048 | 0.0 | 0.034 |
| push of the engine | rocket | 903 | 0.0 | 0.010 | 0.0 | 0.024 |
| events | playernet | 833 | 0.0 | 0.059 | 0.0 | 0.015 |
| words | engine_cmd | 775 | 0.0 | 0.014 | 0.0 | 0.021 |
| loose items | object | 771 | 0.0 | 0.048 | 0.0 | 0.033 |
| prompt | player | 748 | 0.0 | 0.054 | 0.0 | 0.038 |
| shots | helicopter | 661 | 0.0 | 0.037 | 0.0 | 0.033 |
| places | overlays | 634 | 0.0 | 0.026 | 0.0 | 0.023 |
| brakes | car | 633 | 0.0 | 0.008 | 0.0 | 0.009 |
| window of an item | uigrid | 617 | 0.0 | 0.022 | 0.0 | 0.020 |
| middle | whirl | 613 | 0.0 | 0.010 | 0.0 | 0.010 |
| touch | rocket | 573 | 0.0 | 0.009 | 0.0 | 0.011 |
| speed to fit in | ph | 535 | 0.0 | 0.022 | 0.0 | 0.010 |
| meat grinder | small | 535 | 0.0 | 0.008 | 0.0 | 0.035 |
| moments of a blowout | zone | 532 | 0.0 | 0.028 | 0.0 | 0.019 |
| point of a part | ph | 527 | 0.0 | 0.050 | 0.0 | 0.088 |
| room for a body | ragdoll | 503 | 0.0 | 0.026 | 0.0 | 0.072 |
| change of state | ph | 496 | 0.0 | 0.086 | 0.0 | 0.057 |
| feet | ladders | 467 | 0.0 | 0.035 | 0.0 | 0.078 |
| timers | throw | 452 | 0.0 | 0.016 | 0.0 | 0.081 |
| pull | whirl | 435 | 0.0 | 0.109 | 0.0 | 0.090 |
| hits | blasts | 433 | 0.0 | 0.010 | 0.0 | 0.025 |
| bone centre | form | 427 | 0.0 | 0.069 | 0.0 | 0.069 |
| place of a hit | bullet | 427 | 0.0 | 0.095 | 0.0 | 0.114 |
| changes of the picture | mutant_paths | 423 | 0.0 | 0.016 | 0.0 | 0.033 |
| bone | step | 420 | 0.0 | 0.030 | 0.0 | 0.104 |
| sound shock | camfx | 402 | 0.0 | 0.063 | 0.0 | 0.113 |
| roar of a snork | beasts | 399 | 0.0 | 0.012 | 0.0 | 0.076 |
| beeps | detector | 396 | 0.0 | 0.041 | 0.0 | 0.114 |
| distance to walls | cams | 390 | 0.0 | 0.049 | 0.0 | 0.050 |
| speed of a jump | drive | 384 | 0.0 | 0.070 | 0.0 | 0.029 |
| theora | moving | 383 | 0.0 | 0.042 | 0.0 | 0.018 |
| button | uixml | 377 | 0.0 | 0.105 | 0.0 | 0.090 |
| saved memories | memory | 319 | 0.0 | 0.019 | 0.0 | 0.056 |
| animations in smart covers | smartcover | 314 | 0.0 | 0.028 | 0.0 | 0.013 |
| random choices and special kinds | artefact | 305 | 0.0 | 0.031 | 0.0 | 0.044 |
| powers and hits | zone | 270 | 0.0 | 0.085 | 0.0 | 0.062 |
| size of the body | drive | 267 | 0.0 | 0.021 | 0.0 | 0.043 |
| saved places of a body | ragdoll | 264 | 0.0 | 0.025 | 0.0 | 0.008 |
| wind, light and grass | zone | 258 | 0.0 | 0.119 | 0.0 | 0.056 |
| NPCs aim | throw | 250 | 0.0 | 0.055 | 0.0 | 0.116 |
| view from planes | frustum | 224 | 0.0 | 0.200 | 0.0 | 0.041 |
| time | video | 190 | 0.0 | 0.057 | 0.0 | 0.048 |
| saved sounds of NPCs | gsnd | 182 | 0.0 | 0.063 | 0.0 | 0.096 |
| loading and unloading | weapon | 174 | 0.0 | 0.114 | 0.0 | 0.132 |
| money | inventory | 167 | 0.0 | 0.050 | 0.0 | 0.024 |
| how somebody dies | ragdoll | 151 | 0.0 | 0.008 | 0.0 | 0.033 |
| several parts at once | ph | 150 | 0.0 | 0.235 | 0.0 | 0.117 |
| a hit on somebody who stands | drive | 149 | 0.0 | 0.060 | 0.0 | 0.037 |
| mark | shapes | 144 | 0.0 | 0.055 | 0.0 | 0.095 |
| near cells | obstacle | 134 | 0.0 | 0.100 | 0.0 | 0.121 |
| flame | rocket | 127 | 0.0 | 0.073 | 0.0 | 0.160 |
| keys | start | 117 | 0.0 | 0.056 | 0.0 | 0.031 |
| level | profiles | 116 | 0.0 | 0.343 | 0.0 | 0.097 |
| a jump at an enemy | drive | 115 | 0.0 | 0.060 | 0.0 | 0.138 |
| goodwill | relations | 112 | 0.0 | 0.009 | 0.0 | 0.009 |
| pose of an object | ph | 107 | 0.0 | 0.065 | 0.0 | 0.124 |
| console commands of keys | keys | 106 | 0.0 | 0.160 | 0.0 | 0.194 |
| where a led object comes from | follow | 104 | 0.0 | 0.033 | 0.0 | 0.138 |
| next step of a level | level | 94 | 0.0 | 0.023 | 0.0 | 0.019 |
| damage | car | 88 | 0.0 | 0.029 | 0.0 | 0.036 |
| teams | object | 85 | 0.0 | 0.023 | 0.0 | 0.007 |
| push of an explosion | ph | 85 | 0.0 | 0.086 | 0.0 | 0.036 |
| mutants | leftovers | 85 | 0.0 | 0.034 | 0.0 | 0.011 |
| being aimed at | mfight | 82 | 0.0 | 0.109 | 0.0 | 0.043 |
| states | doors | 81 | 0.0 | 0.016 | 0.0 | 0.010 |
| stock of traders | trade | 77 | 0.0 | 0.405 | 0.0 | 0.044 |
| lines of the config | trade | 77 | 0.0 | 0.554 | 0.0 | 0.218 |
| same upgrades | upgrade | 76 | 0.0 | 0.012 | 0.0 | 0.025 |
| equal items | uigrid | 76 | 0.0 | 0.023 | 0.0 | 0.035 |
| parts that vanish | ragdoll | 76 | 0.0 | 0.035 | 0.0 | 0.062 |
| side of a hit | camfx | 76 | 0.0 | 0.284 | 0.0 | 0.207 |
| size and place of a map | map | 74 | 0.0 | 0.021 | 0.0 | 0.025 |
| finding in lists | edits | 71 | 0.0 | 0.649 | 0.0 | 0.140 |
| where a table begins | cross_tables | 68 | 0.0 | 0.019 | 0.0 | 0.018 |
| effects of a hit | mfight | 68 | 0.0 | 0.065 | 0.0 | 0.031 |
| nearest part | ph | 67 | 0.0 | 0.414 | 0.0 | 0.108 |
| double-barrelled guns | extras | 65 | 0.0 | 0.555 | 0.0 | 0.122 |
| weapon of a body | ragdoll | 63 | 0.0 | 0.040 | 0.0 | 0.117 |
| parts | things | 60 | 0.0 | 0.061 | 0.0 | 0.024 |
| formats of pictures | shader_make | 57 | 0.0 | 0.044 | 0.0 | 0.014 |
| topics of conversation | dialogs | 57 | 0.0 | 0.577 | 0.0 | 0.071 |
| directions | doors | 54 | 0.0 | 0.079 | 0.0 | 0.050 |
| loading | shell | 53 | 0.0 | 0.143 | 0.0 | 0.206 |
| camera | uitalk | 48 | 0.0 | 0.157 | 0.0 | 0.140 |
| mass center of shapes | ph | 47 | 0.0 | 0.146 | 0.0 | 0.105 |
| mass of a split-off part | ph | 42 | 0.0 | 0.057 | 0.0 | 0.042 |
| names | overlays | 40 | 0.0 | 0.282 | 0.0 | 0.252 |
| body | rocket | 40 | 0.0 | 0.032 | 0.0 | 0.038 |
| key | drone | 40 | 0.0 | 0.011 | 0.0 | 0.020 |
| shape | ladders | 39 | 0.0 | 0.027 | 0.0 | 0.056 |
| reloading one by one | weapon | 37 | 0.0 | 0.067 | 0.0 | 0.043 |
| what NPCs sell | npcitems | 36 | 0.0 | 1.063 | 0.0 | 0.213 |
| dropped objects | ragdoll | 33 | 0.0 | 0.017 | 0.0 | 0.038 |
| grenades | throw | 32 | 0.0 | 0.006 | 0.0 | 0.055 |
| danger | stalker | 32 | 0.0 | 1.220 | 0.0 | 0.670 |
| drawing a scroll bar | edits | 30 | 0.0 | 0.600 | 0.0 | 0.146 |
| map | uiscreens | 30 | 0.0 | 0.013 | 0.0 | 0.010 |
| questions and answers | uitalk | 30 | 0.0 | 0.107 | 0.0 | 0.029 |
| vertices of shaders | shader_make | 26 | 0.0 | 0.405 | 0.0 | 0.286 |
| limits that were read | cams | 25 | 0.0 | 0.063 | 0.0 | 0.086 |
| rows of tabs | uicontrols | 24 | 0.0 | 0.229 | 0.0 | 0.132 |
| quaternion from matrix | ode | 24 | 0.0 | 0.041 | 0.0 | 0.029 |
| definition | car | 24 | 0.0 | 0.033 | 0.0 | 0.034 |
| message boxes | uicontrols | 22 | 0.0 | 0.141 | 0.0 | 0.214 |
| sight | ride | 22 | 0.0 | 0.012 | 0.0 | 0.090 |
| upgrades | uimenu | 20 | 0.0 | 0.310 | 0.0 | 0.169 |
| ray test | area | 19 | 0.0 | 2.223 | 0.0 | 2.546 |
| step in another box | ph | 18 | 0.0 | 0.052 | 0.0 | 0.038 |
| keys | car | 18 | 0.0 | 0.020 | 0.0 | 0.041 |
| contact without room | ph | 16 | 0.0 | 0.039 | 0.0 | 0.014 |
| times of a dog | beasts | 16 | 0.0 | 0.123 | 0.0 | 0.034 |
| strike | cardoor | 16 | 0.0 | 0.008 | 0.0 | 0.016 |
| what may be installed | upgrade | 15 | 0.0 | 0.926 | 0.0 | 1.094 |
| upgrade | attach | 15 | 0.0 | 0.007 | 0.0 | 0.006 |
| blast against an object | hit | 15 | 0.0 | 1.782 | 0.0 | 0.735 |
| push of a blast | hit | 15 | 0.0 | 0.045 | 0.0 | 0.017 |
| fractures of a split-off part | ph | 15 | 0.0 | 0.474 | 0.0 | 0.397 |
| numbers after a split | ph | 15 | 0.0 | 0.482 | 0.0 | 0.378 |
| keys | uiscreens | 14 | 0.0 | 0.087 | 0.0 | 0.024 |
| false death of a zombie | beasts | 14 | 0.0 | 0.162 | 0.0 | 0.095 |
| mouse capture | uiwnd | 12 | 0.0 | 0.073 | 0.0 | 0.036 |
| phrases | dialogs | 12 | 0.0 | 1.118 | 0.0 | 0.207 |
| double click | uiwnd | 11 | 0.0 | 0.020 | 0.0 | 0.018 |
| pulling a thing | ph | 11 | 0.0 | 0.036 | 0.0 | 0.025 |
| keys and animations | throw | 11 | 0.0 | 0.026 | 0.0 | 0.207 |
| bone | effect | 9 | 0.0 | 0.030 | 0.0 | 0.017 |
| cylinder against ray | ph | 9 | 0.0 | 0.051 | 0.0 | 0.059 |
| kind of game | start | 8 | 0.0 | 0.225 | 0.0 | 0.056 |
| scales and arrows | uihud | 8 | 0.0 | 0.726 | 0.0 | 0.650 |
| money | script_rules | 8 | 0.0 | 0.015 | 0.0 | 0.026 |
| eating | inventory | 7 | 0.0 | 2.048 | 0.0 | 0.525 |
| force of an impulse | drive | 7 | 0.0 | 0.004 | 0.0 | 0.023 |
| hit | small | 7 | 0.0 | 0.010 | 0.0 | 0.063 |
| what comes next | uitalk | 7 | 0.0 | 0.295 | 0.0 | 0.019 |
| numbers | commands | 6 | 0.0 | 0.209 | 0.0 | 0.621 |
| what commands tell | commands | 6 | 0.0 | 0.977 | 0.0 | 0.543 |
| clicks and drops in the menu | uimenu | 6 | 0.0 | 0.855 | 0.0 | 0.331 |
| lists of the menu | uimenu | 6 | 0.0 | 2.396 | 0.0 | 2.705 |
| the minimap's frame | uihud | 6 | 0.0 | 0.765 | 0.0 | 0.045 |
| names | bus | 5 | 0.0 | 0.128 | 0.0 | 0.094 |
| values | bus | 5 | 0.0 | 0.042 | 0.0 | 0.042 |
| parts of things that break | skeleton | 5 | 0.0 | 0.439 | 0.0 | 0.828 |
| moving items in the menu | uimenu | 5 | 0.0 | 1.521 | 0.0 | 0.413 |
| another box | ph | 5 | 0.0 | 1.953 | 0.0 | 0.413 |
| slices of fog | fog_volume | 4 | 0.0 | 2.247 | 0.0 | 1.087 |
| options | client | 4 | 0.0 | 5.162 | 0.0 | 2.382 |
| supply line | spawning | 4 | 0.0 | 0.298 | 0.0 | 0.123 |
| players | server | 4 | 0.0 | 0.774 | 0.0 | 0.336 |
| rotation from axes and angles | ode | 4 | 0.0 | 0.060 | 0.0 | 0.045 |
| ray against sphere or capsule | ode | 4 | 0.0 | 0.864 | 0.0 | 0.103 |
| changes of cameras | cams | 4 | 0.0 | 1.160 | 0.0 | 0.145 |
| coming into the world | playernet | 4 | 0.0 | 0.103 | 0.0 | 0.281 |
| throwing out | whirl | 4 | 0.0 | 0.133 | 0.0 | 0.060 |
| painted | cardoor | 4 | 0.0 | 2.442 | 0.0 | 0.173 |
| rotor | drone | 4 | 0.0 | 0.005 | 0.0 | 0.043 |
| sizes of the sun's maps | light_pass | 3 | 0.0 | 0.077 | 0.0 | 0.394 |
| parts of the line | typing | 3 | 0.0 | 2.565 | 0.0 | 1.496 |
| places of menus | edits | 3 | 0.0 | 0.100 | 0.0 | 0.073 |
| lists of items | inventory | 3 | 0.0 | 2.610 | 0.0 | 0.668 |
| animation of a dog | beasts | 3 | 0.0 | 0.474 | 0.0 | 0.294 |
| history | console | 2 | 0.0 | 0.060 | 0.0 | 0.551 |
| renderers | engine_cmd | 2 | 0.0 | 0.245 | 0.0 | 0.020 |
| reverb | snd | 2 | 0.0 | 0.000 | 0.0 | 0.000 |
| slices of a beam | light_pass | 2 | 0.0 | 4.759 | 0.0 | 0.110 |
| picture of a level | shell | 2 | 0.0 | 14.928 | 0.0 | 16.116 |
| edit box | uixml | 2 | 0.0 | 1.879 | 0.0 | 0.215 |
| numbers | overlays | 2 | 0.0 | 0.822 | 0.0 | 1.553 |
| where the parts of a graph go | cross_tables | 2 | 0.0 | 0.095 | 0.0 | 0.005 |
| table of densities | detail | 2 | 0.0 | 1.688 | 0.0 | 0.676 |
| number of a sector | sector | 2 | 0.0 | 0.065 | 0.0 | 0.125 |
| loading a sector | sector | 2 | 0.0 | 1.072 | 0.0 | 0.130 |
| steps in a frame | ph | 2 | 0.0 | 0.060 | 0.0 | 0.616 |
| place of an item | uigrid | 2 | 0.0 | 0.205 | 0.0 | 0.105 |
| text in an edit box | edits | 2 | 0.0 | 0.892 | 0.0 | 0.416 |
| messages to lists | edits | 2 | 0.0 | 0.516 | 0.0 | 0.271 |
| mouse on menus | edits | 2 | 0.0 | 1.272 | 0.0 | 0.541 |
| round map | map | 2 | 0.0 | 0.842 | 0.0 | 0.686 |
| news | uipda | 2 | 0.0 | 0.060 | 0.0 | 0.170 |
| step on a ladder | ph | 2 | 0.0 | 0.902 | 0.0 | 2.229 |
| length | ladders | 2 | 0.0 | 0.010 | 0.0 | 0.010 |
| time | script_rules | 2 | 0.0 | 0.005 | 0.0 | 0.025 |
| way | knife | 2 | 0.0 | 0.000 | 0.0 | 0.080 |
| voices | uitalk | 2 | 0.0 | 1.924 | 0.0 | 1.778 |
| which game to start | engine_cmd | 1 | 0.0 | 8.346 | 0.0 | 6.963 |
| numbers | engine_cmd | 1 | 0.0 | 2.545 | 0.0 | 0.090 |
| picture size of fog | fog_volume | 1 | 0.0 | 0.130 | 0.0 | 3.006 |
| spline of fog | fog_volume | 1 | 0.0 | 0.190 | 0.0 | 0.010 |
| button without the cursor | controls | 1 | 0.0 | 0.491 | 0.0 | 0.200 |
| answers of scripts | upgrade | 1 | 0.0 | 0.010 | 0.0 | 0.140 |
| jump | ph | 1 | 0.0 | 0.100 | 0.0 | 0.010 |
| entries of the menu of an item | uimenu | 1 | 0.0 | 7.835 | 0.0 | 1.072 |
| widths of lists | edits | 1 | 0.0 | 2.284 | 0.0 | 0.911 |
| saved game | playernet | 1 | 0.0 | 0.511 | 0.0 | 0.160 |
| strength of who carries | ph | 1 | 0.0 | 0.050 | 0.0 | 0.030 |
| which way somebody falls | ragdoll | 1 | 0.0 | 0.301 | 0.0 | 0.260 |
| axis for dragging | ph | 1 | 0.0 | 0.090 | 0.0 | 0.000 |
| limits | mount | 1 | 0.0 | 0.100 | 0.0 | 0.210 |
| oriented box | cdb | 0 | 0.0 | 0.000 | 0.0 | 0.000 |

Measured in another unit:

- shared strings: C++ 227.9, Rust 237.3 processor ticks each
- shared data: C++ 699.3, Rust 482.0 processor ticks each
- text tools: 10790124 calls, C++ 120.7, Rust 108.2 processor ticks each
- adding a file: 1633 files, C++ 3748 clock ticks each, Rust 2341

## In the game (all Rust)

1040 seconds of tour, interface drawn 471095 times (once a frame). Sorted by the whole time.

| Work | Times | ms | us each |
|---|---:|---:|---:|
| bones of a model | 105265523 | 74132.6 | 0.704 |
| filling the lists of the level | 2687317 | 70891.7 | 26.380 |
| going through the visuals of a sector | 2687317 | 57587.0 | 21.429 |
| grass in view | 471328 | 41279.3 | 87.581 |
| interface, drawing | 471095 | 32454.5 | 68.892 |
| a texture from its file | 3958 | 32206.7 | 8137.111 |
| interface, update | 942425 | 22640.1 | 24.023 |
| a texture from what was read | 3958 | 21217.9 | 5360.766 |
| interface, update: open windows and those of scripts | 942425 | 10693.9 | 11.347 |
| interface, update: what the player always sees | 858135 | 9861.5 | 11.492 |
| running an effect or group for a frame, with its rays | 30382730 | 8153.5 | 0.268 |
| making the sprites of an effect | 11270074 | 3265.7 | 0.290 |
| sorting a list of things to draw | 1140811 | 295.7 | 0.259 |
| moving an effect or group | 327284 | 131.6 | 0.402 |
| shared data | 333825 | 79.5 | 0.238 |
| interface, update: small map, part of the last one | 858135 | 43.3 | 0.050 |
| finding equal shaders, passes and lists | 225617 | 34.7 | 0.154 |

## Where the time of a frame goes (all Rust, `-xr_rs_vorbis_on -xr_rs_frame_parts`)

Microseconds a frame, at the resolution of the game on this PC, no vertical sync and no frame limiter. Both levels of the tour,
1040 seconds each. The tables cover 200000 frames of a run, not all of them. What happens in the tour is not the same twice (NPCs,
weather, which level comes second), so 11b against 11c says nothing about their speed.

### Round 11b, 337464 frames in all

```
200000 frames, 3.180 ms on average. Half of them took more than 2.752 ms, 1 in 100 more than 7.342 ms
microseconds a frame                                        average slowest 1%    longest
whole frame                                                  3179.8    20002.9  1037999.5
main thread:
  moving the world on                                         658.1     2048.7  1030933.9
    the level                                                 466.3     1574.5  1029228.5
      updates of objects                                      322.3      527.8     4716.5
      interface and its windows                               106.9      170.9     1758.9
    weather                                                    17.1       18.8      371.5
    places of objects in space                                  0.0        0.0      112.7
  starting and ending particles                                 0.9       29.8      252.0
  getting ready to draw                                        14.2       15.6      365.8
    waiting for the graphics card (Reflex)                      0.0        0.0        0.0
    frame limiter                                               0.1        0.2      207.6
  drawing                                                    2398.1     9065.4   160687.2
    choosing what is in view                                    0.7        1.1      215.1
    the scene                                                1545.7     7368.4    21436.4
      level and things, first part                            490.0     1874.5     5207.5
      grass, hands and pictures of trees                       60.0      110.0    18972.0
      the sun and its shadows                                 397.3      735.6     2558.8
      lamps and their shadows                                 177.1      239.1     2029.0
      putting the picture together                            200.7     3925.2    13357.0
        glass, water, particles and the like                   87.5     3750.0    13132.4
    showing the picture (waits for the graphics card)         686.3     1064.0     9587.3
  waiting for the tasks below                                 103.6     8811.6   287521.0
  everything else                                               4.9       32.0    11529.2
in all parts of the scene together, one can hold another:
  choosing what to draw                                       437.5     1755.0    12449.6, 23.1 times a frame
  sorting it                                                    1.6        2.2      292.4, 25.6 times a frame
  what a new shader needs to know                             117.3      252.5      821.5, 219.2 times a frame
  its textures                                                 33.3       94.1      486.9, 477.2 times a frame
  Direct3D: sending numbers for shaders                        99.7      177.1     3362.6, 2226.4 times a frame
  Direct3D: textures                                           20.2       51.6      411.7, 488.2 times a frame
  Direct3D: states and targets                                  8.6       40.1      399.7, 333.4 times a frame
  Direct3D: shaders and models                                 54.8      120.6      551.5, 4316.5 times a frame
  Direct3D: drawing                                            41.5       96.1      431.5, 4428.0 times a frame
tasks beside it, on other cores:
  rain, then particles                                        119.1     4684.5    15105.9
    before it started                                          13.0       13.4      252.0
    rain                                                       17.5       64.6     2539.7
    particles                                                 101.4     4622.7    14981.6
  grass and what hides behind what                            128.6      163.7      873.8
    before it started                                           9.8       10.4      234.8
  bones                                                       419.3      993.3     2250.6
    before it started                                           9.9       10.7      351.3
  the game beside the frame                                   794.3    15649.2    53271.9
    before it started                                          10.9       11.3      222.6
    interface beside the frame                                  0.2        0.2        9.5
    sounds that NPCs hear                                       5.3       11.9     1149.7
    scheduled updates                                         227.0     1121.0   296831.8
    paths, bullets, map and the like                           39.2      634.1    36164.0
    physics, network and sound                                518.6    14060.6    49936.7
  cleaning up after scripts                                   170.8      264.9    46009.6
    before it started                                           4.7        5.6      214.9
frames that would have been shorter without one of the tasks, and by how much:
  rain, then particles                                          0.0        0.0        0.0, in 0.0% of all frames and 0.0% of the slowest
  grass and what hides behind what                              0.0        0.0        0.0, in 0.0% of all frames and 0.0% of the slowest
  bones                                                         0.0        0.0        0.0, in 0.0% of all frames and 0.0% of the slowest
  the game beside the frame                                     0.0        0.1      192.4, in 0.0% of all frames and 0.1% of the slowest
  cleaning up after scripts                                     6.1      244.2   287509.0, in 12.1% of all frames and 71.0% of the slowest
```

- interface, update: 677139 times, 17840.0 ms, 26.346 us each (Rust)
- interface, update: open windows and those of scripts: 677139 times, 8927.4 ms, 13.184 us each (Rust)
- interface, update: what the player always sees: 607937 times, 7331.8 ms, 12.060 us each (Rust)
- interface, update: small map, part of the last one: 607937 times, 43.3 ms, 0.071 us each (Rust)
- interface, drawing: 337464 times, 23746.2 ms, 70.366 us each (Rust)
- script memory: 1648 rounds in 339674 frames, resting in 88.6% of them, not keeping up in 0.1%; scripts used 70802 KB at most and took 22.59 KB a frame

### Round 11c, 471095 frames in all

```
200000 frames, 1.953 ms on average. Half of them took more than 0.995 ms, 1 in 100 more than 6.696 ms
microseconds a frame                                        average slowest 1%    longest
whole frame                                                  1953.4     8564.1  1127421.1
main thread:
  moving the world on                                         536.4     1597.1  1120638.6
    the level                                                 350.3      891.5   516802.4
      updates of objects                                      232.5      360.5     4439.3
      interface and its windows                                90.2      146.9     1384.6
    weather                                                    22.1      315.6   602053.8
    places of objects in space                                  0.0        0.0       10.3
  starting and ending particles                                 0.4        0.6      264.1
  getting ready to draw                                        14.0       14.8      318.6
    waiting for the graphics card (Reflex)                      0.0        0.0        0.0
    frame limiter                                               0.1        0.1       43.0
  drawing                                                    1362.0     6275.0    22208.4
    choosing what is in view                                    0.7        0.7      231.4
    the scene                                                 741.4     2450.3    21826.4
      level and things, first part                            202.8      713.4     2058.1
      grass, hands and pictures of trees                       37.7       71.2    18749.3
      the sun and its shadows                                 167.6      470.4     1483.8
      lamps and their shadows                                 112.8      705.4     3493.0
      putting the picture together                            113.3      185.7      778.9
        glass, water, particles and the like                   21.7       60.4      500.0
    showing the picture (waits for the graphics card)         466.3     3655.9     6960.6
  waiting for the tasks below                                  37.0      666.3   293531.9
  everything else                                               3.7       10.3     2396.6
in all parts of the scene together, one can hold another:
  choosing what to draw                                       185.4      712.6    16717.4, 19.9 times a frame
  sorting it                                                    0.9        2.2      290.2, 18.4 times a frame
  what a new shader needs to know                              68.4      202.7      785.6, 120.0 times a frame
  its textures                                                 15.6       55.3      377.4, 212.0 times a frame
  Direct3D: sending numbers for shaders                        46.1      163.9     3114.4, 978.6 times a frame
  Direct3D: textures                                            9.3       31.3      334.5, 217.2 times a frame
  Direct3D: states and targets                                  6.4       13.4      329.8, 197.2 times a frame
  Direct3D: shaders and models                                 24.3      111.7      493.7, 1795.9 times a frame
  Direct3D: drawing                                            17.1       74.1      491.9, 1783.2 times a frame
tasks beside it, on other cores:
  rain, then particles                                         33.6       95.2      561.8
    before it started                                          12.6       13.2      300.1
    rain                                                        8.3       28.9     2663.1
    particles                                                  25.1       68.9      750.4
  grass and what hides behind what                             76.6      125.4      587.2
    before it started                                           9.1       10.2      288.6
  bones                                                       174.8      494.0     1472.5
    before it started                                           9.2       10.5      212.8
  the game beside the frame                                   451.8     1451.9    78358.1
    before it started                                           9.7       11.6      250.8
    interface beside the frame                                  0.2        0.2      216.0
    sounds that NPCs hear                                       2.8        5.0      741.9
    scheduled updates                                         128.6      648.6   303346.3
    paths, bullets, map and the like                           27.5      558.2    33951.7
    physics, network and sound                                289.2      417.8    78331.3
  cleaning up after scripts                                   128.8      401.7     8787.2
    before it started                                           5.0        5.8      149.9
frames that would have been shorter without one of the tasks, and by how much:
  rain, then particles                                          0.0        0.0        0.0, in 0.0% of all frames and 0.0% of the slowest
  grass and what hides behind what                              0.0        0.0        0.0, in 0.0% of all frames and 0.0% of the slowest
  bones                                                         0.0        0.0        0.0, in 0.0% of all frames and 0.0% of the slowest
  the game beside the frame                                     0.0        0.3      697.2, in 0.0% of all frames and 0.1% of the slowest
  cleaning up after scripts                                     9.8      177.1   293517.8, in 39.3% of all frames and 9.8% of the slowest
```

- interface, update: 942425 times, 22640.1 ms, 24.023 us each (Rust)
- interface, update: open windows and those of scripts: 942425 times, 10693.9 ms, 11.347 us each (Rust)
- interface, update: what the player always sees: 858135 times, 9861.5 ms, 11.492 us each (Rust)
- interface, update: small map, part of the last one: 858135 times, 43.3 ms, 0.050 us each (Rust)
- interface, drawing: 471095 times, 32454.5 ms, 68.892 us each (Rust)
- script memory: 1774 rounds in 471329 frames, resting in 75.5% of them, not keeping up in 0.0%; scripts used 67553 KB at most and took 20.50 KB a frame

## Speed: round 7b against round 11

One place (bench3), 800x600, so that the processor is the limit, 45 seconds a run, one after the other. 11c was not measured.

| Run | Build | Frames | Mean ms | Median ms | 99th ms | Slowest hundredth ms |
|---:|---|---:|---:|---:|---:|---:|
| 1 | 7b | 18450 | 2.059 | 1.960 | 3.212 | 3.746 |
| 2 | 11 | 20903 | 1.817 | 1.766 | 2.820 | 3.234 |
| 3 | 7b | 19004 | 1.999 | 1.916 | 2.974 | 3.436 |
| 4 | 11 | 22469 | 1.691 | 1.584 | 2.547 | 2.945 |
| 5 | 7b | 18636 | 2.039 | 1.948 | 3.108 | 3.640 |
| 6 | 11 | 22149 | 1.715 | 1.642 | 2.613 | 2.988 |

Mean of three: 2.032 against 1.741 ms, 14 % less; less in each of the three pairs.

## Loading: round 11 with textures in Rust and in C++ (`-xr_rs_texture_files_off`)

`texture_lod 0`. Seconds from the start to the main menu, and from there into bench3. The first run only warms the file cache. "From its
file" and "from what was read" count all 2631 textures, on several threads at once, so their sum is longer than the loading.

| Run | Textures | Menu s | Level s | From its file, ms in all | ms each | From what was read, ms in all | ms each |
|---|---|---:|---:|---:|---:|---:|---:|
| 1 | Rust (warms) | 1.88 | 6.25 | 25735.7 | 9.78 | 18603.2 | 7.07 |
| 2 | Rust | 1.93 | 6.19 | 25632.9 | 9.74 | 18462.0 | 7.02 |
| 3 | C++ | 1.89 | 6.15 | 24101.6 | 9.16 | 17024.8 | 6.47 |
| 4 | Rust | 1.88 | 6.23 | 25655.0 | 9.75 | 18492.4 | 7.03 |
| 5 | C++ | 1.89 | 6.19 | 24357.9 | 9.26 | 17161.1 | 6.52 |
| 6 | Rust | 1.85 | 6.23 | 25872.4 | 9.83 | 18680.3 | 7.10 |
| 7 | C++ | 1.88 | 6.17 | 24299.3 | 9.24 | 17180.5 | 6.53 |

With Rust 2267 of the 2631 go straight to Direct3D and 364 through D3DX. No gain: the menu takes the same, the level and each texture a
little longer. In the all-Rust tours above `texture_lod` was 2 (0 in the compared one), and then every texture goes through D3DX (3958 of 3958 in 11c).

## Memory: 25 minutes in one place, round 11c

Second level (l11_pripyat), 38 NPCs near the player, who only looks around. All Rust, `texture_lod 2`. The process every minute:

```
08:58:51 private 4842 MB, working set 1909 MB, handles 825, threads 74
08:59:51 private 5297 MB, working set 2135 MB, handles 830, threads 72
09:00:51 private 5286 MB, working set 2126 MB, handles 830, threads 72
09:01:51 private 5341 MB, working set 2150 MB, handles 829, threads 70
09:02:51 private 5441 MB, working set 2221 MB, handles 829, threads 70
09:03:51 private 5438 MB, working set 2218 MB, handles 833, threads 72
09:04:51 private 5446 MB, working set 2227 MB, handles 835, threads 72
09:05:51 private 5465 MB, working set 2246 MB, handles 829, threads 70
09:06:51 private 5478 MB, working set 2259 MB, handles 829, threads 70
09:07:51 private 5460 MB, working set 2241 MB, handles 829, threads 70
09:08:51 private 5482 MB, working set 2262 MB, handles 831, threads 71
09:09:51 private 5481 MB, working set 2262 MB, handles 833, threads 71
09:10:51 private 5493 MB, working set 2265 MB, handles 829, threads 70
09:11:52 private 5494 MB, working set 2266 MB, handles 829, threads 70
09:12:52 private 5508 MB, working set 2271 MB, handles 829, threads 70
09:13:52 private 5513 MB, working set 2276 MB, handles 829, threads 70
09:14:52 private 5512 MB, working set 2276 MB, handles 829, threads 70
09:15:52 private 5530 MB, working set 2289 MB, handles 829, threads 70
09:16:52 private 5522 MB, working set 2282 MB, handles 829, threads 70
09:17:52 private 5518 MB, working set 2278 MB, handles 829, threads 70
09:18:52 private 5522 MB, working set 2282 MB, handles 829, threads 70
09:19:52 private 5512 MB, working set 2272 MB, handles 829, threads 70
09:20:52 private 5516 MB, working set 2277 MB, handles 829, threads 70
09:21:52 private 5516 MB, working set 2278 MB, handles 829, threads 70
09:22:52 private 5523 MB, working set 2284 MB, handles 829, threads 70
09:23:52 private 5524 MB, working set 2287 MB, handles 829, threads 70
09:24:52 private 5541 MB, working set 2305 MB, handles 829, threads 70
09:25:52 private 5546 MB, working set 2305 MB, handles 829, threads 70
09:26:52 private 5537 MB, working set 2296 MB, handles 829, threads 70
09:27:52 private 5533 MB, working set 2292 MB, handles 829, threads 70
```

Scripts (`collectgarbage`), MB, minute 0 to 25: 38.7 39.3 38.7 40.3 41.1 38.2 39.4 43.5 43.8 38.5 41.1 43.8 39.3 40.7 44.7 43.4 43.0 43.1 41.4 42.9 39.0 39.8 39.2 39.5 39.1 40.6.

The first five minutes are loading, the change of level and the tour of the village. The clock time of minute 0 was not noted; the run ended at 09:28:31, after minute 25.
