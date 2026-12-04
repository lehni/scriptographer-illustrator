// Patterns whose tiles are spaced and further apart reach Illustrator as Paper.js draws them.
//@paper
var dot = Path.circle({ center: [6, 6], radius: 5, fillColor: 'black', strokeColor: null });
var dots = new PatternDefinition(dot, { size: [12, 12], spacing: [4, 2], pitch: [1.5, 1], name: 'dots' });
Path.rectangle({ point: [100, 100], size: [80, 80], strokeColor: null, fillColor: { pattern: dots } });
//@jsx
var d = app.activeDocument;
var item = d.pathItems[0];
var options = new RasterizeOptions();
options.resolution = 72;
options.antiAliasingMethod = AntiAliasingMethod.None;
d.rasterize(item.duplicate(), item.visibleBounds, options);
item.fillColor.pattern.name
//@expect
dots
//@paper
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
print(difference / (raster.width * raster.height) < 0.05 ? 'same' : 'different');
//@expect
same
