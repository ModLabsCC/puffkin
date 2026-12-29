# Lines, styles, letters, backgrounds and opacity.
summon text_display ~0 ~11 ~18 {Tags:["display_scene"],alignment:"left",text:"one\nand a longer line"}
summon text_display ~-3 ~11 ~18 {Tags:["display_scene"],alignment:"center",text:"one\nand a longer line"}
summon text_display ~-6 ~11 ~18 {Tags:["display_scene"],alignment:"right",text:"one\nand a longer line"}
summon text_display ~-9 ~11 ~18 {Tags:["display_scene"],text:[{text:"red ",color:"red"},{text:"bold ",bold:true},{text:"italic ",italic:true},{text:"underlined",underlined:true}]}
summon text_display ~-12 ~11 ~18 {Tags:["display_scene"],text:"äöü ñ Привет 你好 ☃ 😀"}
summon text_display ~-15 ~11 ~18 {Tags:["display_scene"],background:-65536,text:"red background"}
summon text_display ~0 ~13 ~18 {Tags:["display_scene"],default_background:true,text:"default background"}
summon text_display ~-3 ~13 ~18 {Tags:["display_scene"],background:0,text:"no background"}
summon text_display ~-6 ~13 ~18 {Tags:["display_scene"],text_opacity:-128b,text:"half see-through"}
summon text_display ~-9 ~13 ~18 {Tags:["display_scene"],see_through:true,text:"through walls"}
summon text_display ~-12 ~13 ~18 {Tags:["display_scene"],shadow:true,text:"shadow"}
summon text_display ~-15 ~13 ~18 {Tags:["display_scene"],line_width:40,text:"these words need several lines"}
