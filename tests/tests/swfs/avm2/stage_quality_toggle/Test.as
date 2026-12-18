package {
import flash.display.BitmapData;
import flash.display.Shape;
import flash.display.Sprite;

[SWF(width="40", height="40", backgroundColor="#FFFFFF")]
public class Test extends Sprite {
    public function Test() {
        var initialQuality:String = stage.quality.toLowerCase();
        var finalQuality:String = initialQuality == "low" ? "high" : "low";

        stage.quality = "low";
        var low:BitmapData = drawSquare();
        stage.quality = "high";
        var high:BitmapData = drawSquare();
        stage.quality = "low";
        var lowAgain:BitmapData = drawSquare();

        trace("low: anti-aliased: " + hasPartialAlpha(low));
        trace("high: anti-aliased: " + hasPartialAlpha(high));
        trace("low again: anti-aliased: " + hasPartialAlpha(lowAgain));

        // Content may change the quality many times per frame, e.g. around draw() calls.
        var toggled:Array = [];
        for (var i:int = 0; i < 100; i++) {
            stage.quality = "high";
            stage.quality = "high";
            toggled.push(hasPartialAlpha(drawSquare()));
            stage.quality = "low";
            stage.quality = "low";
            toggled.push(hasPartialAlpha(drawSquare()));
        }
        trace("toggled: " + toggled.slice(0, 4) + " (all consistent: " + (toggled.join() == repeat("true,false", 100)) + ")");

        // The stage is rendered with the last quality set before the frame is drawn.
        stage.quality = finalQuality;
        stage.quality = initialQuality;
        stage.quality = finalQuality;
        trace("final quality differs from the initial one: " + (stage.quality.toLowerCase() != initialQuality));

        addChild(createSquare());
    }

    private function createSquare():Shape {
        var shape:Shape = new Shape();
        shape.graphics.beginFill(0x000000);
        shape.graphics.drawRect(10.25, 10.25, 20, 20);
        shape.graphics.endFill();
        return shape;
    }

    private function drawSquare():BitmapData {
        var bitmapData:BitmapData = new BitmapData(40, 40, true, 0);
        bitmapData.draw(createSquare());
        return bitmapData;
    }

    private function hasPartialAlpha(bitmapData:BitmapData):Boolean {
        for (var y:int = 0; y < bitmapData.height; y++) {
            for (var x:int = 0; x < bitmapData.width; x++) {
                var alpha:uint = bitmapData.getPixel32(x, y) >>> 24;
                if (alpha != 0 && alpha != 0xFF) {
                    return true;
                }
            }
        }
        return false;
    }

    private function repeat(value:String, count:int):String {
        var values:Array = [];
        for (var i:int = 0; i < count; i++) {
            values.push(value);
        }
        return values.join();
    }
}
}
