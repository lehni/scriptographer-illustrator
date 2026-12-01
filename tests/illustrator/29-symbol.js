// Symbol definitions become symbols of the document, and symbol items their instances.
//@paper
var definition = new SymbolDefinition(Path.circle({ center: [0, 0], radius: 10, fillColor: 'red', strokeColor: null }));
definition.name = 'dot';
var first = new SymbolItem(definition);
first.position = [100, 100];
var second = new SymbolItem(definition);
second.position = [200, 100];
second.scale(2);
//@jsx
var d = app.activeDocument;
var items = d.symbolItems;
// New documents come with symbols of their own:
[d.symbols.getByName('dot').name, items.length, items[0].symbol == items[1].symbol,
    Math.round(items[0].width), Math.round(items[1].width)].join(' ')
//@expect
dot 2 true 40 20
