// Pattern definitions become patterns of the document, and pattern colours fill with them where
// Illustrator draws the tiles as Paper.js does, written and read again.
//@paper
var bar = Path.rectangle({ point: [0, 0], size: [10, 5], fillColor: 'black', strokeColor: null });
var bars = new PatternDefinition(bar, { size: [20, 30], name: 'bars' });
Path.rectangle({
    point: [100, 100], size: [80, 80], strokeColor: null,
    fillColor: { pattern: bars, matrix: new Matrix().translate(10, 3).rotate(30).scale(1.5, 1) }
});
//@jsx
var d = app.activeDocument;
var item = d.pathItems[0];
[d.patterns.getByName('bars').name, item.fillColor.typename, item.fillColor.pattern.name,
    d.swatches.getByName('bars').color.typename].join(' ')
//@expect
bars PatternColor bars PatternColor
//@jsx
// What Illustrator draws, rasterized, here and in a new document, which reads the pattern anew:
function rasterize(d, item) {
    var options = new RasterizeOptions();
    options.resolution = 72;
    options.antiAliasingMethod = AntiAliasingMethod.None;
    d.rasterize(item.duplicate(), item.visibleBounds, options);
}
var d = app.activeDocument, other = app.documents.add(DocumentColorSpace.RGB);
var item = d.pathItems[0];
rasterize(other, item.duplicate(other));
app.activeDocument = d;
rasterize(d, item);
'ok'
//@expect
ok
//@paper
function compare() {
    var path = project.getItem({ class: Path }), raster = project.getItem({ class: Raster });
    var drawn = path.rasterize({ resolution: 72, insert: false });
    var lightness = function(color) {
        return (0.3 * color.red + 0.59 * color.green + 0.11 * color.blue) * color.alpha + 1 - color.alpha;
    };
    var difference = 0;
    for (var y = 0; y < raster.height; y++)
        for (var x = 0; x < raster.width; x++)
            difference += Math.abs(lightness(raster.getPixel(x, y)) - lightness(drawn.getPixel(x, y)));
    // Only edges differ, as Paper.js smoothes them:
    return difference / (raster.width * raster.height) < 0.05 ? 'same' : 'different';
}
print(compare());
//@expect
same
//@jsx
app.activeDocument = app.documents[1];
'ok'
//@expect
ok
//@paper
function compare() {
    var path = project.getItem({ class: Path }), raster = project.getItem({ class: Raster });
    var drawn = path.rasterize({ resolution: 72, insert: false });
    var lightness = function(color) {
        return (0.3 * color.red + 0.59 * color.green + 0.11 * color.blue) * color.alpha + 1 - color.alpha;
    };
    var difference = 0;
    for (var y = 0; y < raster.height; y++)
        for (var x = 0; x < raster.width; x++)
            difference += Math.abs(lightness(raster.getPixel(x, y)) - lightness(drawn.getPixel(x, y)));
    // Only edges differ, as Paper.js smoothes them:
    return difference / (raster.width * raster.height) < 0.05 ? 'same' : 'different';
}
print(compare(), project.getItem({ class: Path }).fillColor.pattern.item.children.length);
//@expect
same 1
//@jsx
app.activeDocument.close(SaveOptions.DONOTSAVECHANGES);
'ok'
//@expect
ok
//@paper
// A selection whose pattern fills differ only in their matrices doesn't share a fill colour:
var shifted = project.getItem({ class: Path }).clone();
shifted.fillColor = { pattern: shifted.fillColor.pattern, matrix: new Matrix().translate(5, 0) };
project.selectedItems.forEach(function(item) { item.selected = false; });
project.getItems({ class: Path }).forEach(function(item) { item.selected = true; });
//@jsx
app.activeDocument.selection.length
//@expect
2
//@paper
var color = project.currentStyle.fillColor;
print(color && color.type == 'pattern' ? 'shared' : 'not shared');
//@expect
not shared
