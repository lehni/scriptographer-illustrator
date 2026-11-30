// A group a script makes becomes a group with its children, bottom first.
//@paper
new Group([
    new Path.Rectangle({ point: [0, 0], size: [10, 10], name: 'bottom' }),
    new Path.Rectangle({ point: [20, 0], size: [10, 10], name: 'top' })
]);
//@jsx
var g = app.activeDocument.groupItems;
// Illustrator lists the top one first:
[g.length, g[0].pageItems.length, g[0].pageItems[0].name, g[0].pageItems[1].name].join(",")
//@expect
1,2,top,bottom
