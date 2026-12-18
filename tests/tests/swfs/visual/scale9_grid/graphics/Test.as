package {
    import flash.display.*;
    import flash.geom.Matrix;
    import flash.geom.Rectangle;

    [SWF(width="560", height="420", backgroundColor="#FFFFFF")]
    public class Test extends Sprite {
        // The panel is 40x30 with a 2px border and 8px corners. With the stroke its bounds
        // are (-1, -1, 42, 32), so the fixed slices are 11px wide/tall on every side.
        private static const GRID:Rectangle = new Rectangle(10, 10, 20, 10);

        public function Test() {
            // The last column is unscaled, as a reference for the fixed slices.
            var scales:Array = [[3, 1], [1, 3], [2.5, 2], [0.4, 0.4], [1, 1]];
            var xs:Array = [20, 170, 240.5, 400, 480];
            for (var i:int = 0; i < scales.length; i++) {
                place(panel(true), xs[i], 20, scales[i][0], scales[i][1]);
                place(panel(false), xs[i], 140, scales[i][0], scales[i][1]);
            }

            // A child sprite scales normally, a child shape is sliced like the parent's drawing.
            var nested:Sprite = panel(true);
            var circle:Sprite = new Sprite();
            circle.graphics.beginFill(0xCC3333);
            circle.graphics.drawCircle(20, 15, 6);
            nested.addChild(circle);
            var marker:Shape = new Shape();
            marker.graphics.beginFill(0x33AA33);
            marker.graphics.drawRect(3, 3, 5, 5);
            nested.addChild(marker);
            place(nested, 20, 270, 3, 2);

            // Rotated objects ignore the grid.
            var rotated:Sprite = panel(true);
            place(rotated, 180, 270, 2, 2);
            rotated.rotation = 10;

            // A shape's own grid applies to its graphics.
            var shape:Shape = new Shape();
            drawPanel(shape.graphics, 0x66AAFF);
            shape.scale9Grid = GRID;
            place(shape, 280, 270, 2, 3);

            // Gradients are stretched over the whole outline.
            var gradient:Sprite = new Sprite();
            var m:Matrix = new Matrix();
            m.createGradientBox(40, 30);
            gradient.graphics.lineStyle(2, 0x000000);
            gradient.graphics.beginGradientFill(GradientType.LINEAR, [0xFF0000, 0x0000FF], [1, 1], [0, 255], m);
            gradient.graphics.drawRoundRect(0, 0, 40, 30, 16, 16);
            gradient.scale9Grid = GRID;
            place(gradient, 380, 270, 4, 2);

            // Shape children used as masks are sliced like the shapes they're copies of. The
            // corners of the pill cross the grid lines.
            var bar:Sprite = new Sprite();
            var back:Shape = new Shape();
            drawPill(back.graphics, 0x999999);
            bar.addChild(back);
            var fill:Sprite = new Sprite();
            fill.graphics.beginFill(0xDD4444);
            fill.graphics.drawRect(0, 0, 30, 30);
            bar.addChild(fill);
            var fillMask:Shape = new Shape();
            drawPill(fillMask.graphics, 0x000000);
            bar.addChild(fillMask);
            fill.mask = fillMask;
            bar.scale9Grid = GRID;
            place(bar, 20, 375, 3, 1);

            var s:Sprite = new Sprite();
            trace("default: " + s.scale9Grid);
            s.scale9Grid = new Rectangle(1.5, 2.25, 10, 20);
            trace("set: " + s.scale9Grid);
            s.scale9Grid = null;
            trace("cleared: " + s.scale9Grid);
            trace("shape: " + shape.scale9Grid);
        }

        private function panel(withGrid:Boolean):Sprite {
            var sprite:Sprite = new Sprite();
            drawPanel(sprite.graphics, withGrid ? 0x66AAFF : 0xFFCC66);
            if (withGrid) {
                sprite.scale9Grid = GRID;
            }
            return sprite;
        }

        private function drawPanel(g:Graphics, color:uint):void {
            g.lineStyle(2, 0x000000);
            g.beginFill(color);
            g.drawRoundRect(0, 0, 40, 30, 16, 16);
            g.endFill();
            g.lineStyle();
            g.beginFill(0xFFFFFF);
            g.drawRect(18, 13, 4, 4);
            g.endFill();
        }

        private function drawPill(g:Graphics, color:uint):void {
            g.beginFill(color);
            g.drawRoundRect(0, 0, 40, 30, 24, 24);
            g.endFill();
        }

        private function place(obj:DisplayObject, x:Number, y:Number, sx:Number, sy:Number):void {
            obj.x = x;
            obj.y = y;
            obj.scaleX = sx;
            obj.scaleY = sy;
            addChild(obj);
        }
    }
}
