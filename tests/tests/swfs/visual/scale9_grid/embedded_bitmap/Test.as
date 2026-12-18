package {
    import flash.display.Sprite;

    // Compiled with mxmlc, which turns the embedded image into a sprite with a
    // DefineScalingGrid tag and one bitmap-filled rectangle per slice.
    [SWF(width="400", height="300", backgroundColor="#FFFFFF")]
    public class Test extends Sprite {
        [Embed(source="frame.png", scaleGridTop="10", scaleGridBottom="20", scaleGridLeft="10", scaleGridRight="30")]
        private static const Frame:Class;

        public function Test() {
            place(10, 10, 1, 1);
            place(70, 10, 6, 1);
            place(10, 60, 1, 5);
            place(70, 60, 4, 3);
            place(70, 170, 8, 3);
            place(10, 220, 0.5, 0.5);
            var rotated:Sprite = place(300, 50, 2, 2);
            rotated.rotation = 15;
            trace(new Frame().scale9Grid);
        }

        private function place(x:Number, y:Number, sx:Number, sy:Number):Sprite {
            var frame:Sprite = new Frame();
            frame.x = x;
            frame.y = y;
            frame.scaleX = sx;
            frame.scaleY = sy;
            addChild(frame);
            return frame;
        }
    }
}
