package {
import flash.display.Shape;
import flash.display.Sprite;
import flash.events.Event;
import flash.events.EventDispatcher;

[SWF(width="100", height="100")]
public class Test extends Sprite {
    private var log:Array = [];
    private var dispatcher:EventDispatcher = new EventDispatcher();
    private var offStageShape:Shape = new Shape();
    private var removedDispatcher:EventDispatcher = new EventDispatcher();

    public function Test() {
        listen(stage, "stage");
        listen(this, "root");
        listen(offStageShape, "offStageShape");
        listen(dispatcher, "dispatcher");

        var removedListener:Function = createListener(removedDispatcher, "removedDispatcher");
        removedDispatcher.addEventListener(Event.ACTIVATE, removedListener);
        removedDispatcher.addEventListener(Event.DEACTIVATE, removedListener);
        removedDispatcher.removeEventListener(Event.ACTIVATE, removedListener);
        removedDispatcher.removeEventListener(Event.DEACTIVATE, removedListener);

        addEventListener(Event.ENTER_FRAME, onEnterFrame);
    }

    private function listen(target:EventDispatcher, name:String):void {
        var listener:Function = createListener(target, name);
        target.addEventListener(Event.ACTIVATE, listener);
        target.addEventListener(Event.DEACTIVATE, listener);
    }

    // Listeners only log, as the order in which broadcast listeners
    // of different objects are called is not specified.
    private function createListener(target:EventDispatcher, name:String):Function {
        return function(e:Event):void {
            log.push(e.type + " " + name
                + " target=" + (e.target === target)
                + " currentTarget=" + (e.currentTarget === target)
                + " eventPhase=" + e.eventPhase
                + " bubbles=" + e.bubbles
                + " cancelable=" + e.cancelable);
        };
    }

    private function onEnterFrame(e:Event):void {
        if (log.length == 0) {
            return;
        }
        trace("--");
        log.sort();
        for each (var entry:String in log) {
            trace("  " + entry);
        }
        log = [];
    }
}
}
