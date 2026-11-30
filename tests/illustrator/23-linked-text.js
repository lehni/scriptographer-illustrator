// Linked text items are linked frames of one story, which the first one's content fills.
//@paper
var first = new AreaText(new Rectangle(40, 40, 100, 30));
var second = new AreaText(new Rectangle(40, 100, 100, 30));
first.link(second);
first.content = 'Words that flow on from the first frame into the second one, as they don\'t fit';
//@jsx
var frames = app.activeDocument.textFrames;
var a = frames[1], b = frames[0];
[app.activeDocument.stories.length, a.nextFrame == b || b.nextFrame == a, a.story.contents == b.story.contents].join(' ')
//@expect
1 true true
