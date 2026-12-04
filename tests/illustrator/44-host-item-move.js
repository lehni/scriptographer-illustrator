// Moving an object Paper.js has no class for (a HostItem, here a placed PDF) moves Illustrator's
// art, and each move starts from where the last one left it.
//@jsx
var d = app.activeDocument, image = d.placedItems.add();
image.file = new File("/Users/lehni/Development/Scriptographer/scriptographer-illustrator/tests/illustrator/images/square.pdf");
image.position = [0, 0];
Math.round(image.left)
//@expect
0
//@paper
var item = project.getItem({ class: HostItem });
item.translate([10, 0]);
print(item.className);
//@expect
HostItem
//@paper
project.getItem({ class: HostItem }).translate([10, 0]);
//@jsx
Math.round(app.activeDocument.placedItems[0].left)
//@expect
20
