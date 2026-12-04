// A script effect gets the item with its fill and its stroke, which Illustrator hands effects as a
// copy of the path for each, and what it returns keeps them.
//@paper
new Effect({
    type: 'shrink',
    label: 'Shrink',
    parameters: {},
    onApply(event) {
        var art = event.art;
        print(art.className, art.fillColor, art.strokeColor, art.strokeWidth);
        art.scale(0.5);
        return art;
    }
});
var path = Path.rectangle({
    point: [10, 20], size: [100, 50],
    fillColor: 'red', strokeColor: 'blue', strokeWidth: 4
});
path.addEffect({ type: 'shrink' });
//@jsx
var d = app.activeDocument;
d.pageItems[0].selected = true;
app.executeMenuCommand('expandStyle');
var fills = [], strokes = [];
for (var i = 0; i < d.pathItems.length; i++) {
    var item = d.pathItems[i];
    if (item.filled) fills.push(Math.round(item.fillColor.red));
    if (item.stroked) strokes.push(Math.round(item.strokeColor.blue) + '/' + item.strokeWidth);
}
[fills.join(','), strokes.join(','), Math.round(d.pathItems[0].width)].join(' ')
//@expect
255 255/4 50
