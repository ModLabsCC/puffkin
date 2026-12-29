# The same transformation for each kind of display.
$summon block_display ~$(x) ~$(y) ~6 {Tags:["display_scene"],billboard:"$(billboard)",Rotation:$(rotation),transformation:$(transformation),block_state:{Name:"minecraft:oak_stairs",Properties:{facing:"east"}}}
$summon item_display ~$(x) ~$(y) ~10 {Tags:["display_scene"],billboard:"$(billboard)",Rotation:$(rotation),transformation:$(transformation),item:{id:"minecraft:diamond_pickaxe"}}
$summon item_display ~$(x) ~$(y) ~14 {Tags:["display_scene"],billboard:"$(billboard)",Rotation:$(rotation),transformation:$(transformation),item:{id:"minecraft:oak_stairs"}}
$summon text_display ~$(x) ~$(y) ~18 {Tags:["display_scene"],billboard:"$(billboard)",Rotation:$(rotation),transformation:$(transformation),text:"Fg $(x)"}
