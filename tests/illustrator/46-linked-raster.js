// Placed images read as linked rasters: at their place and size, with their file's URL, pixels to
// read, and moves that keep the link; embed() embeds them, and copies stay linked.
//@jsx
var d = app.activeDocument;
function place(file, x, y) {
    var image = d.placedItems.add();
    image.file = new File("/Users/lehni/Development/Scriptographer/scriptographer-illustrator/tests/illustrator/images" + '/' + file);
    image.position = [x, y];
    return image;
}
place('72.png', 0, 0);
place('144.png', 200, 0);
d.placedItems.length
//@expect
2
//@paper
var rasters = project.getItems({ class: Raster });
rasters.forEach(function(raster) {
    var b = raster.bounds;
    print(raster.linked.replace(/.*\//, ''), raster.size, [b.x, b.y, b.width, b.height].map(Math.round));
});
//@expect
72.png { width: 146, height: 146 } [0, 0, 146, 146]
144.png { width: 146, height: 146 } [200, 0, 73, 73]
//@paper
var raster = project.getItems({ class: Raster })[0];
print(raster.getPixel(73, 73).alpha > 0);
try {
    raster.setPixel(0, 0, 'red');
} catch (e) {
    print(e.message);
}
raster.position.x += 10;
//@expect
true
Unable to change an image linked to a file: call embed() first.
//@jsx
var d = app.activeDocument;
[d.placedItems.length, Math.round(d.placedItems[1].left)].join(' ')
//@expect
2 10
//@paper
var raster = project.getItems({ class: Raster })[1];
raster.clone().position.y += 100;
//@jsx
app.activeDocument.placedItems.length
//@expect
3
//@paper
var raster = project.getItems({ class: Raster })[0];
raster.embed();
raster.setPixel(0, 0, 'red');
//@jsx
var d = app.activeDocument;
[d.placedItems.length, d.rasterItems.length, d.rasterItems[0].embedded].join(' ')
//@expect
2 1 true
