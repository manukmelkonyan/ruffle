package {
import flash.display.Sprite;
import flash.events.Event;
import flash.events.MouseEvent;
import flash.utils.getQualifiedClassName;

[SWF(width="100", height="100")]
public class Test extends Sprite {
    private var started:Boolean = false;

    public function Test() {
        stage.addEventListener(Event.MOUSE_LEAVE, function(e:Event):void {
            trace("  " + e.type
                + " class=" + getQualifiedClassName(e)
                + " target=" + (e.target === stage)
                + " eventPhase=" + e.eventPhase
                + " bubbles=" + e.bubbles
                + " cancelable=" + e.cancelable);
        });

        stage.addEventListener(MouseEvent.MOUSE_MOVE, function(e:MouseEvent):void {
            started = true;
        });

        // Marks frame boundaries once input has started arriving.
        addEventListener(Event.ENTER_FRAME, function(e:Event):void {
            if (started) {
                trace("frame");
            }
        });
    }
}
}
