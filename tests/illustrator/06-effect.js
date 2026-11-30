// An effect a script defines is a live effect, which draws what onApply() makes of its art.
//@paper
new Effect({
    type: 'double',
    label: 'Double',
    parameters: {},
    onApply(event) {
        event.art.scale(2);
        return event.art;
    }
});
//@jsx
var r = app.activeDocument.pathItems.rectangle(-20, 10, 100, 50);
r.stroked = false;
r.applyEffect('<LiveEffect name="Scriptographer double"><Dict data=""/></LiveEffect>');
var b = app.activeDocument.pageItems[0].visibleBounds;
[b[2] - b[0], b[1] - b[3]].join(",")
//@expect
200,100
