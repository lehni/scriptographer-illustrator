// Symbols keep their clip groups, written and read.
//@paper
var mask = Path.rectangle({ point: [0, 0], size: [10, 10] });
var dot = Path.circle({ center: [10, 10], radius: 8, fillColor: 'red', strokeColor: null });
var group = new Group([mask, dot]);
group.clipped = true;
var definition = new SymbolDefinition(group);
definition.name = 'clipped';
new SymbolItem(definition).position = [100, 100];
//@jsx
var d = app.activeDocument;
d.symbolItems[0].breakLink();
var group;
for (var i = 0; i < d.groupItems.length; i++)
    if (d.groupItems[i].clipped) group = d.groupItems[i];
var masks = 0;
for (var i = 0; group && i < group.pathItems.length; i++)
    if (group.pathItems[i].clipping) masks++;
[!!group, masks].join(' ')
//@expect
true 1
//@jsx
var d = app.activeDocument;
var group = d.groupItems.add();
group.pathItems.ellipse(0, 0, 20, 20);
group.pathItems.rectangle(0, 0, 10, 10);
group.clipped = true;
var symbol = d.symbols.add(group);
symbol.name = 'masked';
group.remove();
d.symbolItems.add(symbol);
'ok'
//@expect
ok
//@paper
var definition = project.getItems({ class: SymbolItem }).filter(function(item) {
    return item.definition.name == 'masked';
})[0].definition;
var clipped = definition.item.getItem({ class: Group, clipped: true });
print(!!clipped, clipped && clipped.children.filter(function(child) { return child.clipMask; }).length);
//@expect
true 1
