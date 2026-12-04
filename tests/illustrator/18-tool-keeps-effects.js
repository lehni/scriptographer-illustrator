// An effect stays drawn while the tool changes its item's style as the mouse moves, as tools
// that keep their state in the style do.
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
var box = Path.rectangle({ point: [10, 20], size: [100, 50], name: 'box', strokeColor: null });
box.addEffect({ type: 'grow', parameters: { factor: 3 } });
// The console keeps its tool from earlier runs:
tool.onMouseDown = tool.onMouseDrag = tool.onMouseUp = tool.onMouseMove = null;
tool.onMouseMove = function(event) {
    box.fillColor = 'red';
};
//@tool
select
move 0 0
move 10 0
move 20 0
//@jsx
var b = app.activeDocument.pageItems[0].visibleBounds;
[Math.round(b[2] - b[0]), Math.round(b[1] - b[3])].join(",")
//@expect
300,150
