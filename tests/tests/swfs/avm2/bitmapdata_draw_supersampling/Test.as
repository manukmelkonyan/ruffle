package {
    import flash.display.BitmapData;
    import flash.display.BlendMode;
    import flash.display.Shape;
    import flash.display.Sprite;
    import flash.display.StageQuality;
    import flash.geom.ColorTransform;
    import flash.geom.Matrix;
    import flash.geom.Rectangle;

    // Checks that BitmapData.draw() anti-aliases display objects on an ordered sub-pixel grid:
    // 2x2 at MEDIUM and 4x4 at HIGH/BEST, sampled at the sub-pixel centres. A pixel's alpha
    // must then be exactly round(k * 255 / N^2) when k of its N^2 samples are covered.
    public class Test extends Sprite {
        public function Test() {
            var levels:Array = [];
            for (var k:int = 0; k <= 16; k++) {
                levels.push(Math.round(k * 255 / 16));
            }

            testHighCorners();
            testMediumCorners();
            testGridSpacing();
            testSlivers();
            testCircle(levels);
            testOpaqueTarget();
            testColorTransform();
            testClipRect();
            testTiles();
            testBlendModes();
            testSubtreeBlendModes(levels);
            testHairline();
            testLowQuality();
            testStageQuality();
        }

        private static function rect(x:Number, y:Number, w:Number, h:Number, color:uint = 0xFFFFFF):Shape {
            var shape:Shape = new Shape();
            shape.graphics.beginFill(color);
            shape.graphics.drawRect(x, y, w, h);
            shape.graphics.endFill();
            return shape;
        }

        private static function drawn(source:Shape, quality:String, width:int = 8, height:int = 8):BitmapData {
            var bd:BitmapData = new BitmapData(width, height, true, 0);
            bd.drawWithQuality(source, null, null, null, null, false, quality);
            return bd;
        }

        private static function alphaAt(bd:BitmapData, x:int, y:int):uint {
            return bd.getPixel32(x, y) >>> 24;
        }

        private static function hex(value:uint):String {
            return "0x" + value.toString(16).toUpperCase();
        }

        private static function check(label:String, actual:*, expected:*):void {
            if (actual === expected) {
                trace(label + " = " + actual + " ok");
            } else {
                trace(label + " = " + actual + " FAIL, expected " + expected);
            }
        }

        private static function coverage(k:int, samples:int):uint {
            return Math.round(k * 255 / samples);
        }

        // A white rect whose left/top edges are at quarter-pixel offsets into pixel (2, 2).
        private static function testHighCorners():void {
            trace("// HIGH, quarter-pixel edges");
            for (var j:int = 0; j < 4; j++) {
                for (var i:int = 0; i < 4; i++) {
                    var bd:BitmapData = drawn(rect(2 + j / 4, 2 + i / 4, 4 - j / 4, 4 - i / 4), StageQuality.HIGH);
                    var label:String = "left +" + (j / 4) + " top +" + (i / 4);
                    check(label + ": corner", alphaAt(bd, 2, 2), coverage((4 - j) * (4 - i), 16));
                    check(label + ": top edge", alphaAt(bd, 3, 2), coverage(4 * (4 - i), 16));
                    check(label + ": left edge", alphaAt(bd, 2, 3), coverage((4 - j) * 4, 16));
                    check(label + ": inside", hex(bd.getPixel32(3, 3)), hex(0xFFFFFFFF));
                    check(label + ": outside", hex(bd.getPixel32(1, 1)), hex(0));
                }
            }
        }

        private static function testMediumCorners():void {
            trace("// MEDIUM, half-pixel edges");
            for (var j:int = 0; j < 2; j++) {
                for (var i:int = 0; i < 2; i++) {
                    var bd:BitmapData = drawn(rect(2 + j / 2, 2 + i / 2, 4 - j / 2, 4 - i / 2), StageQuality.MEDIUM);
                    var label:String = "left +" + (j / 2) + " top +" + (i / 2);
                    check(label + ": corner", alphaAt(bd, 2, 2), coverage((2 - j) * (2 - i), 4));
                    check(label + ": top edge", alphaAt(bd, 3, 2), coverage(2 * (2 - i), 4));
                    check(label + ": left edge", alphaAt(bd, 2, 3), coverage((2 - j) * 2, 4));
                    check(label + ": inside", hex(bd.getPixel32(3, 3)), hex(0xFFFFFFFF));
                }
            }
        }

        // MEDIUM samples at 0.25 and 0.75, HIGH at 0.125, 0.375, 0.625 and 0.875.
        private static function testGridSpacing():void {
            trace("// Sample grid spacing");
            check("MEDIUM left +0.3", alphaAt(drawn(rect(2.3, 2, 3.7, 4), StageQuality.MEDIUM), 2, 3), coverage(1, 2));
            check("MEDIUM left +0.7", alphaAt(drawn(rect(2.7, 2, 3.3, 4), StageQuality.MEDIUM), 2, 3), coverage(1, 2));
            check("HIGH left +0.3", alphaAt(drawn(rect(2.3, 2, 3.7, 4), StageQuality.HIGH), 2, 3), coverage(3, 4));
            check("HIGH left +0.7", alphaAt(drawn(rect(2.7, 2, 3.3, 4), StageQuality.HIGH), 2, 3), coverage(1, 4));
            check("BEST left +0.3", alphaAt(drawn(rect(2.3, 2, 3.7, 4), StageQuality.BEST), 2, 3), coverage(3, 4));
        }

        // Slivers narrower than a sub-pixel are seen only if they cover a sample centre.
        private static function testSlivers():void {
            trace("// Slivers");
            check("0.1px sliver over sample column 3.125", alphaAt(drawn(rect(3.1, 2, 0.1, 4), StageQuality.HIGH), 3, 3), coverage(4, 16));
            check("0.1px sliver between sample columns", alphaAt(drawn(rect(3.2, 2, 0.1, 4), StageQuality.HIGH), 3, 3), 0);
            check("0.1px square over sample (3.125, 2.125)", alphaAt(drawn(rect(3.1, 2.1, 0.1, 0.1), StageQuality.HIGH), 3, 2), coverage(1, 16));
            check("0.1px square between samples", alphaAt(drawn(rect(3.2, 2.2, 0.1, 0.1), StageQuality.HIGH), 3, 2), 0);
            check("MEDIUM: 0.1px sliver over sample column 3.25", alphaAt(drawn(rect(3.2, 2, 0.1, 4), StageQuality.MEDIUM), 3, 3), coverage(2, 4));
            check("MEDIUM: 0.1px sliver between sample columns", alphaAt(drawn(rect(3.1, 2, 0.1, 4), StageQuality.MEDIUM), 3, 3), 0);
        }

        private static function testCircle(levels:Array):void {
            trace("// Circle");
            var circle:Shape = new Shape();
            circle.graphics.beginFill(0xFFFFFF);
            circle.graphics.drawCircle(25.37, 25.61, 20.3);
            circle.graphics.endFill();
            var bd:BitmapData = drawn(circle, StageQuality.HIGH, 52, 52);
            var seen:Object = {};
            var distinct:int = 0;
            var unexpected:Array = [];
            for (var y:int = 0; y < bd.height; y++) {
                for (var x:int = 0; x < bd.width; x++) {
                    var a:uint = alphaAt(bd, x, y);
                    if (!seen[a]) {
                        seen[a] = true;
                        distinct++;
                        if (levels.indexOf(a) < 0) {
                            unexpected.push(a);
                        }
                    }
                }
            }
            check("alpha levels outside the 17 of a 4x4 grid", unexpected.join(","), "");
            check("more than the 5 levels of 4 samples", distinct > 5, true);
        }

        private static function testOpaqueTarget():void {
            trace("// Opaque target");
            var bd:BitmapData = new BitmapData(8, 8, false, 0x000000);
            bd.drawWithQuality(rect(2.25, 2.5, 3.75, 3.5), null, null, null, null, false, StageQuality.HIGH);
            var corner:uint = coverage(3 * 2, 16);
            var top:uint = coverage(4 * 2, 16);
            check("corner", hex(bd.getPixel32(2, 2)), hex(0xFF000000 | corner << 16 | corner << 8 | corner));
            check("top edge", hex(bd.getPixel32(3, 2)), hex(0xFF000000 | top << 16 | top << 8 | top));
            check("inside", hex(bd.getPixel32(3, 3)), hex(0xFFFFFFFF));
            check("outside", hex(bd.getPixel32(1, 1)), hex(0xFF000000));
        }

        // Fully covered pixels must match an unsupersampled draw; edges scale the same alpha.
        private static function testColorTransform():void {
            trace("// Colour transform");
            var transform:ColorTransform = new ColorTransform(1, 0.25, 0, 0.6, 0, 0, 64, 0);
            var high:BitmapData = new BitmapData(8, 8, true, 0);
            high.drawWithQuality(rect(2.25, 2.5, 3.75, 3.5), null, transform, null, null, false, StageQuality.HIGH);
            var low:BitmapData = new BitmapData(8, 8, true, 0);
            low.drawWithQuality(rect(2.25, 2.5, 3.75, 3.5), null, transform, null, null, false, StageQuality.LOW);
            var inside:uint = alphaAt(high, 3, 3);
            check("inside matches LOW", hex(high.getPixel32(3, 3)), hex(low.getPixel32(3, 3)));
            check("corner alpha", alphaAt(high, 2, 2), uint(Math.round(6 * inside / 16)));
            check("top edge alpha", alphaAt(high, 3, 2), uint(Math.round(8 * inside / 16)));
        }

        // Flash doesn't transform the clip rect by the draw matrix.
        private static function testClipRect():void {
            trace("// Clip rect");
            var bd:BitmapData = new BitmapData(16, 16, true, 0);
            bd.drawWithQuality(rect(0, 0, 10, 10), new Matrix(0.75, 0, 0, 0.75, 2.25, 2), null, null, new Rectangle(4, 4, 8, 8), false, StageQuality.HIGH);
            check("inside", hex(bd.getPixel32(5, 5)), hex(0xFFFFFFFF));
            check("right edge of shape", alphaAt(bd, 9, 5), coverage(3 * 4, 16));
            check("bottom edge of shape", alphaAt(bd, 5, 9), coverage(4 * 2, 16));
            check("covered, left of clip", alphaAt(bd, 3, 5), 0);
            check("covered, above clip", alphaAt(bd, 5, 3), 0);
            check("right of shape, inside clip", alphaAt(bd, 10, 5), 0);
        }

        // Draws larger than one supersampled tile must not show seams.
        private static function testTiles():void {
            trace("// Tiles");
            var big:BitmapData = drawn(rect(0.25, 10.5, 1099.5, 19.75), StageQuality.HIGH, 1100, 40);
            var reference:Array = column(big, 1);
            var seams:Array = [];
            for (var x:int = 2; x < 1099; x++) {
                if (column(big, x).join(",") != reference.join(",")) {
                    seams.push(x);
                }
            }
            check("columns differing from column 1", seams.join(","), "");
            check("top edge", alphaAt(big, 600, 10), coverage(4 * 2, 16));
            check("bottom edge", alphaAt(big, 600, 30), coverage(4 * 1, 16));
            check("left edge", alphaAt(big, 0, 20), coverage(3 * 4, 16));
            check("right edge", alphaAt(big, 1099, 20), coverage(3 * 4, 16));
            check("inside", hex(big.getPixel32(512, 20)), hex(0xFFFFFFFF));

            // A diamond straddling a tile boundary, compared with the same diamond drawn
            // 480px to the left into a bitmap small enough for a single tile.
            var shapes:Sprite = new Sprite();
            shapes.addChild(rect(0, 0, 1100, 1));
            var diamond:Shape = new Shape();
            diamond.graphics.beginFill(0xFFFFFF);
            diamond.graphics.moveTo(492.1, 30);
            diamond.graphics.lineTo(512.1, 10);
            diamond.graphics.lineTo(532.1, 30);
            diamond.graphics.lineTo(512.1, 50);
            diamond.graphics.lineTo(492.1, 30);
            diamond.graphics.endFill();
            shapes.addChild(diamond);
            var wide:BitmapData = new BitmapData(1100, 60, true, 0);
            wide.drawWithQuality(shapes, null, null, null, null, false, StageQuality.HIGH);
            var narrow:BitmapData = new BitmapData(100, 60, true, 0);
            narrow.drawWithQuality(shapes, new Matrix(1, 0, 0, 1, -480, 0), null, null, null, false, StageQuality.HIGH);
            var mismatches:int = 0;
            var partial:int = 0;
            for (var y:int = 2; y < 60; y++) {
                for (x = 0; x < 100; x++) {
                    var expected:uint = narrow.getPixel32(x, y);
                    if (wide.getPixel32(x + 480, y) != expected) {
                        mismatches++;
                    }
                    var a:uint = expected >>> 24;
                    if (a != 0 && a != 255) {
                        partial++;
                    }
                }
            }
            check("diamond pixels differing across the tile boundary", mismatches, 0);
            check("diamond has anti-aliased edges", partial > 0, true);
        }

        private static function column(bd:BitmapData, x:int):Array {
            var values:Array = [];
            for (var y:int = 0; y < bd.height; y++) {
                values.push(bd.getPixel32(x, y));
            }
            return values;
        }

        private static function testBlendModes():void {
            trace("// Blend modes");
            var corner:uint = coverage(3 * 2, 16);

            var subtract:BitmapData = new BitmapData(8, 8, false, 0xFFFFFF);
            subtract.drawWithQuality(rect(2.25, 2.5, 3.75, 3.5), null, null, BlendMode.SUBTRACT, null, false, StageQuality.HIGH);
            var rest:uint = 255 - corner;
            check("SUBTRACT corner", hex(subtract.getPixel32(2, 2)), hex(0xFF000000 | rest << 16 | rest << 8 | rest));
            check("SUBTRACT inside", hex(subtract.getPixel32(3, 3)), hex(0xFF000000));
            check("SUBTRACT outside", hex(subtract.getPixel32(1, 1)), hex(0xFFFFFFFF));

            var erase:BitmapData = new BitmapData(8, 8, true, 0xFFFFFFFF);
            erase.drawWithQuality(rect(2.25, 2.5, 3.75, 3.5), null, null, BlendMode.ERASE, null, false, StageQuality.HIGH);
            check("ERASE corner alpha", alphaAt(erase, 2, 2), 255 - corner);
            check("ERASE inside", hex(erase.getPixel32(3, 3)), hex(0));
            check("ERASE outside", hex(erase.getPixel32(1, 1)), hex(0xFFFFFFFF));
        }

        // Blend modes inside the source that need the target's pixels must still work
        // (they aren't supersampled); inside a layer they don't need them.
        private static function testSubtreeBlendModes(levels:Array):void {
            trace("// Blend modes inside the source");
            var multiplied:Sprite = new Sprite();
            var grey:Shape = rect(2.25, 2.5, 3.75, 3.5, 0x808080);
            grey.blendMode = BlendMode.MULTIPLY;
            multiplied.addChild(grey);
            var high:BitmapData = new BitmapData(8, 8, false, 0x4080C0);
            high.drawWithQuality(multiplied, null, null, null, null, false, StageQuality.HIGH);
            var low:BitmapData = new BitmapData(8, 8, false, 0x4080C0);
            low.drawWithQuality(multiplied, null, null, null, null, false, StageQuality.LOW);
            check("MULTIPLY with the target, inside matches LOW", hex(high.getPixel32(3, 3)), hex(low.getPixel32(3, 3)));
            check("MULTIPLY with the target, outside", hex(high.getPixel32(1, 1)), hex(0xFF4080C0));

            var layer:Sprite = new Sprite();
            layer.blendMode = BlendMode.LAYER;
            layer.addChild(rect(2.25, 2.5, 3.75, 3.5));
            layer.addChild(multiplied);
            high = new BitmapData(8, 8, true, 0);
            high.drawWithQuality(layer, null, null, null, null, false, StageQuality.HIGH);
            low = new BitmapData(8, 8, true, 0);
            low.drawWithQuality(layer, null, null, null, null, false, StageQuality.LOW);
            check("MULTIPLY in a layer, inside matches LOW", hex(high.getPixel32(3, 3)), hex(low.getPixel32(3, 3)));
            check("MULTIPLY in a layer, corner alpha", alphaAt(high, 2, 2), coverage(3 * 2, 16));
        }

        // Hairlines stay one pixel wide, not one sub-pixel.
        private static function testHairline():void {
            trace("// Hairline");
            var outline:Shape = new Shape();
            outline.graphics.lineStyle(0, 0xFFFFFF);
            outline.graphics.drawRect(1, 2.5, 7, 5);
            var bd:BitmapData = drawn(outline, StageQuality.HIGH, 10, 10);
            check("line centred on row 2", alphaAt(bd, 5, 2), 255);
            check("row above", alphaAt(bd, 5, 1), 0);
            check("row below", alphaAt(bd, 5, 3), 0);
        }

        private static function testLowQuality():void {
            trace("// LOW is not anti-aliased");
            check("left +0.25", alphaAt(drawn(rect(2.25, 2, 3.75, 4), StageQuality.LOW), 2, 3), 255);
            check("left +0.75", alphaAt(drawn(rect(2.75, 2, 3.25, 4), StageQuality.LOW), 2, 3), 0);
        }

        private function testStageQuality():void {
            trace("// draw() uses the stage quality");
            var bd:BitmapData;
            stage.quality = StageQuality.MEDIUM;
            bd = new BitmapData(8, 8, true, 0);
            bd.draw(rect(2.3, 2, 3.7, 4));
            check("MEDIUM", alphaAt(bd, 2, 3), coverage(1, 2));
            stage.quality = StageQuality.BEST;
            bd = new BitmapData(8, 8, true, 0);
            bd.draw(rect(2.3, 2, 3.7, 4));
            check("BEST", alphaAt(bd, 2, 3), coverage(3, 4));
            stage.quality = StageQuality.HIGH;
        }
    }
}
