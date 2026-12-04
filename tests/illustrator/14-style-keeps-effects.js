// A script that changes an item's paint keeps its effects.
//@paper
new Effect({
    type: 'grow',
    label: 'Grow',
    parameters: { factor: { value: 2 } },
    onApply(event) {
        event.art.scale(this.factor);
        return event.art;
    }
});
var path = Path.rectangle({ point: [10, 20], size: [100, 50], name: 'box', strokeColor: null });
path.addEffect({ type: 'grow', parameters: { factor: 3 } });
//@paper
project.activeLayer.children['box'].fillColor = 'red';
//@jsx
var b = app.activeDocument.pageItems[0].visibleBounds;
[Math.round(b[2] - b[0]), Math.round(b[1] - b[3])].join(",")
//@expect
300,150
