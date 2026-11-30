// An effect gets the item's path as it is, also when Illustrator paints it with a fill and a
// stroke: path methods work on it.
//@paper
new Effect({
    type: 'outline',
    label: 'Outline',
    onApply(event) {
        var art = event.art;
        art.strokeWidth = 20;
        return art.outline({ insert: false });
    }
});
var path = new Path.Rectangle({
    point: [10, 20],
    size: [100, 50],
    fillColor: 'red',
    strokeColor: 'black'
});
path.addEffect({ type: 'outline' });
//@jsx
var b = app.activeDocument.pageItems[0].visibleBounds;
[Math.round(b[2] - b[0]), Math.round(b[1] - b[3])].join(",")
//@expect
120,70
