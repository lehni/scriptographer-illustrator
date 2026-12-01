// The document's symbols read as Paper.js's definitions, their instances as symbol items.
//@jsx
var d = app.activeDocument;
var circle = d.pathItems.ellipse(0, 0, 20, 20);
var symbol = d.symbols.add(circle);
symbol.name = 'ring';
circle.remove();
var instance = d.symbolItems.add(symbol);
instance.position = [100, -100];
"ok"
//@paper
var item = project.activeLayer.firstChild;
// Illustrator's symbols hold their art in a group:
print(item.className, item.definition.name, item.definition.item.className,
        item.definition.item.firstChild.className);
//@expect
SymbolItem ring Group Path
