package {
import flash.display.Sprite;
import flash.events.Event;
import flash.events.MouseEvent;
import flash.text.TextField;
import flash.text.TextFormat;

[SWF(width="200", height="100")]
public class Test extends Sprite {
    [Embed(source="TestFont.ttf", fontName="TestFont", embedAsCFF="false", unicodeRange="U+0061-U+0064")]
    private var TestFont:Class;

    private var enabledField:TextField;
    private var disabledField:TextField;
    private var changed:Boolean = false;
    private var step:int = 0;

    public function Test() {
        stage.scaleMode = "noScale";

        enabledField = createField("enabled", 0);
        disabledField = createField("disabled", 100);

        trace("enabled.mouseWheelEnabled: " + enabledField.mouseWheelEnabled);
        disabledField.mouseWheelEnabled = false;
        trace("disabled.mouseWheelEnabled: " + disabledField.mouseWheelEnabled);

        addEventListener(Event.ENTER_FRAME, onEnterFrame);
    }

    private function createField(name:String, x:Number):TextField {
        var tf:TextField = new TextField();
        tf.name = name;
        tf.x = x;
        tf.width = 100;
        tf.height = 100;
        tf.multiline = true;
        tf.embedFonts = true;
        tf.defaultTextFormat = new TextFormat("TestFont", 20);
        for (var i:int = 0; i < 20; i++) {
            tf.appendText("a\n");
        }
        tf.addEventListener(MouseEvent.MOUSE_WHEEL, function(e:MouseEvent):void {
            trace(tf.name + ": " + e.type + " delta=" + e.delta + " scrollV=" + tf.scrollV);
            changed = true;
        });
        addChild(tf);
        return tf;
    }

    private function onEnterFrame(e:Event):void {
        if (!changed) {
            return;
        }
        changed = false;
        trace("enabled.scrollV=" + enabledField.scrollV + " disabled.scrollV=" + disabledField.scrollV);

        if (step == 0) {
            step++;
            disabledField.mouseWheelEnabled = true;
            trace("disabled.mouseWheelEnabled: " + disabledField.mouseWheelEnabled);
        }
    }
}
}
