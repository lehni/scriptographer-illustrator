// An item's script effects are Illustrator's live effects on its art: added by the script, they
// draw, and the script reads them back with their parameters.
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
//@jsx
var b = app.activeDocument.pageItems[0].visibleBounds;
[Math.round(b[2] - b[0]), Math.round(b[1] - b[3])].join(",")
//@expect
300,150
//@paper
var effect = project.activeLayer.children['box'].effects[0];
print(effect.type + ' ' + effect.parameters.factor);
//@expect
grow 3
