# Basic shapes.

shape triangle
adj adj=50000
x = w * pin(0, adj, 1e5)/1e5
text x/2,cy,x/2+cx,h
drag x,0 : adj 0..1e5
site 270 x,0
site 180 x/2,cy
site 90 0,h
site 90 x,h
site 90 w,h
site 0 x/2+cx,cy
path
  M 0,h L x,0 w,h Z

shape rtTriangle
text w/12,h*7/12,w*7/12,h*11/12
site 270 0,0
site 180 0,cy
site 90 0,h
site 90 cx,h
site 0 w,h
site 0 cx,cy
path
  M 0,h L 0,0 w,h Z

shape diamond flowChartDecision
text w/4,h/4,w*0.75,h*0.75
path
  M 0,cy L cx,0 w,cy cx,h Z

shape parallelogram
adj adj=25000
most = 1e5 * w/ss
a = pin(0, adj, most)
x = ss * a/1e5
# The text moves in with the slant.
in = (1 + 5 * a/most)/12
y = pin(0, h * cx/x, h)
text in*w,in*h,w-in*w,h-in*h
drag x,0 : adj 0..most
site 270 cx,h-y
site 270 w-(w-x)/2,0
site 0 w-x/2,cy
site 90 (w-x)/2,h
site 90 cx,y
site 180 x/2,cy
path
  M 0,h L x,0 w,0 w-x,h Z

shape trapezoid
adj adj=25000
most = 5e4 * w/ss
a = pin(0, adj, most)
x = ss * a/1e5
text w/3*a/most,h/3*a/most,w-w/3*a/most,h
drag x,0 : adj 0..most
site 270 cx,0
site 180 x/2,cy
site 90 cx,h
site 0 w-x/2,cy
path
  M 0,h L x,0 w-x,0 w,h Z

shape nonIsoscelesTrapezoid
adj adj1=25000 adj2=25000
most = 5e4 * w/ss
a = pin(0, adj1, most)
b = pin(0, adj2, most)
x1 = ss * a/1e5
x2 = w - ss * b/1e5
text w/3*a/most,h/3*max(a,b)/most,w-w/3*b/most,h
drag x1,0 : adj1 0..most
drag x2,0 : adj2 0..most
site 0 (w+x2)/2,cy
site 90 cx,h
site 180 x1/2,cy
site 270 cx,0
path
  M 0,h L x1,0 x2,0 w,h Z

# Regular polygons and stars reach past their box by hf and vf, so that
# their points touch its sides.

shape pentagon
adj hf=105146 vf=110557
rx = cx * hf/1e5
ry = cy * vf/1e5
my = cy * vf/1e5
x1 = cx - rx*cos(18)
x2 = cx - rx*cos(54)
y1 = my - ry*sin(18)
y2 = my + ry*sin(54)
text x2,y1*(cx-x2)/(cx-x1),w-x2,y2
site 270 cx,0
site 180 x1,y1
site 90 x2,y2
site 90 w-x2,y2
site 0 w-x1,y1
path
  M x1,y1 L cx,0 w-x1,y1 w-x2,y2 x2,y2 Z

shape hexagon
adj adj=25000 vf=115470
most = 5e4 * w/ss
a = pin(0, adj, most)
x = ss * a/1e5
dy = cy * vf/1e5 * sin(60)
# The text's margin, in 24ths of the box.
n = if(a - most/2, 1 + 6*a/most, 2 + 4*a/most)
text w*n/24,h*n/24,w-w*n/24,h-h*n/24
drag x,0 : adj 0..most
site 0 w,cy
site 90 w-x,cy+dy
site 90 x,cy+dy
site 180 0,cy
site 270 x,cy-dy
site 270 w-x,cy-dy
path
  M 0,cy L x,cy-dy w-x,cy-dy w,cy w-x,cy+dy x,cy+dy Z

shape heptagon
adj hf=102572 vf=105210
rx = cx * hf/1e5
ry = cy * vf/1e5
my = cy * vf/1e5
p = 360/7
x1 = rx * sin(p)
x2 = rx * sin(2*p)
x3 = rx * sin(3*p)
y1 = my - ry*cos(p)
y2 = my - ry*cos(2*p)
y3 = my - ry*cos(3*p)
text cx-x1,y1,cx+x1,h-y1
site 0 cx+x1,y1
site 0 cx+x2,y2
site 90 cx+x3,y3
site 90 cx-x3,y3
site 180 cx-x2,y2
site 180 cx-x1,y1
site 270 cx,0
path
  M cx-x2,y2 L cx-x1,y1 cx,0 cx+x1,y1 cx+x2,y2 cx+x3,y3 cx-x3,y3 Z

shape octagon
adj adj=29289
c = ss * pin(0, adj, 5e4)/1e5
text c/2,c/2,w-c/2,h-c/2
drag c,0 : adj 0..5e4
site 0 w,c
site 0 w,h-c
site 90 w-c,h
site 90 c,h
site 180 0,h-c
site 180 0,c
site 270 c,0
site 270 w-c,0
path
  M 0,c L c,0 w-c,0 w,c w,h-c w-c,h c,h 0,h-c Z

shape decagon
adj vf=105146
ry = cy * vf/1e5
x1 = cx - cx*cos(36)
x2 = cx - cx*cos(72)
y1 = cy - ry*sin(72)
y2 = cy - ry*sin(36)
text x1,y2,w-x1,h-y2
site 0 w-x1,y2
site 0 w,cy
site 0 w-x1,h-y2
site 90 w-x2,h-y1
site 90 x2,h-y1
site 180 x1,h-y2
site 180 0,cy
site 180 x1,y2
site 270 x2,y1
site 270 w-x2,y1
path
  M 0,cy L x1,y2 x2,y1 w-x2,y1 w-x1,y2 w,cy w-x1,h-y2 w-x2,h-y1 x2,h-y1 x1,h-y2 Z

shape dodecagon
x1 = w * 2894/21600
x2 = w * 7906/21600
y1 = h * 2894/21600
y2 = h * 7906/21600
text x1,y1,w-x1,h-y1
site 0 w-x1,y1
site 0 w,y2
site 0 w,h-y2
site 0 w-x1,h-y1
site 90 w-x2,h
site 90 x2,h
site 180 x1,h-y1
site 180 0,h-y2
site 180 0,y2
site 180 x1,y1
site 270 x2,0
site 270 w-x2,0
path
  M 0,y2 L x1,y1 x2,0 w-x2,0 w-x1,y1 w,y2 w,h-y2 w-x1,h-y1 w-x2,h x2,h x1,h-y1 0,h-y2 Z

shape ellipse flowChartConnector
text ox,oy,w-ox,h-oy
sites oval
path
  E cx,cy,cx,cy

shape teardrop
adj adj=100000
a = pin(0, adj, 2e5)/1e5
x = cx + cx*a
y = cy - cy*a
text ox,oy,w-ox,h-oy
drag x,0 : adj 0..2e5
site 0 w,cy
site 90 w-ox,h-oy
site 90 cx,h
site 180 ox,h-oy
site 180 0,cy
site 180 ox,oy
site 270 cx,0
site 270 x,y
path
  M 0,cy A cx,cy,180,90 Q (cx+x)/2,0,x,y Q w,(cy+y)/2,w,cy A cx,cy,0,90 A cx,cy,90,90 Z

shape pie
adj adj1=0 adj2=16200000
from = pin(0, adj1, 21599999)/6e4
to = pin(0, adj2, 21599999)/6e4
sweep = if(to-from, to-from, to-from+360)
x1 = crossx(0,0,cos(from),sin(from),cx,cy)
y1 = crossy(0,0,cos(from),sin(from),cx,cy)
x2 = crossx(0,0,cos(to),sin(to),cx,cy)
y2 = crossy(0,0,cos(to),sin(to),cx,cy)
text ox,oy,w-ox,h-oy
drag cx+x1,cy+y1 : adj1 0..21599999
drag cx+x2,cy+y2 : adj2 0..21599999
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w,cy
path
  M cx+x1,cy+y1 A cx,cy,from,sweep L cx,cy Z

shape chord
adj adj1=2700000 adj2=16200000
from = pin(0, adj1, 21599999)/6e4
to = pin(0, adj2, 21599999)/6e4
sweep = if(to-from, to-from, to-from+360)
x1 = cx + crossx(0,0,cos(from),sin(from),cx,cy)
y1 = cy + crossy(0,0,cos(from),sin(from),cx,cy)
x2 = cx + crossx(0,0,cos(to),sin(to),cx,cy)
y2 = cy + crossy(0,0,cos(to),sin(to),cx,cy)
text ox,oy,w-ox,h-oy
drag x1,y1 : adj1 0..21599999
drag x2,y2 : adj2 0..21599999
site 0 x1,y1
site 90 x2,y2
site 180 (x1+x2)/2,(y1+y2)/2
path
  M x1,y1 A cx,cy,from,sweep Z

shape arc
adj adj1=16200000 adj2=0
from = pin(0, adj1, 21599999)/6e4
to = pin(0, adj2, 21599999)/6e4
sweep = if(to-from, to-from, to-from+360)
x1 = cx + crossx(0,0,cos(from),sin(from),cx,cy)
y1 = cy + crossy(0,0,cos(from),sin(from),cx,cy)
x2 = cx + crossx(0,0,cos(to),sin(to),cx,cy)
y2 = cy + crossy(0,0,cos(to),sin(to),cx,cy)
text bounds
drag x1,y1 : adj1 0..21599999
drag x2,y2 : adj2 0..21599999
site from-90 x1,y1
site to+90 x2,y2
site 90 cx,cy
path noline
  M x1,y1 A cx,cy,from,sweep L cx,cy Z
path fill:none
  M x1,y1 A cx,cy,from,sweep

shape blockArc
adj adj1=10800000 adj2=0 adj3=25000
from = pin(0, adj1, 21599999)/6e4
to = pin(0, adj2, 21599999)/6e4
sweep = if(to-from, to-from, to-from+360)
d = ss * pin(0, adj3, 5e4)/1e5
rx = cx - d
ry = cy - d
x1 = cx + crossx(0,0,cos(from),sin(from),cx,cy)
y1 = cy + crossy(0,0,cos(from),sin(from),cx,cy)
x2 = cx + crossx(0,0,cos(to),sin(to),rx,ry)
y2 = cy + crossy(0,0,cos(to),sin(to),rx,ry)
x3 = cx + crossx(0,0,cos(from),sin(from),rx,ry)
y3 = cy + crossy(0,0,cos(from),sin(from),rx,ry)
x4 = cx + crossx(0,0,cos(to),sin(to),cx,cy)
y4 = cy + crossy(0,0,cos(to),sin(to),cx,cy)
mid = from + sweep/2
text bounds
drag x1,y1 : adj1 0..21599999
drag x2,y2 : adj2 0..21599999; adj3 0..5e4
site from-90 (x1+x3)/2,(y1+y3)/2
site to+90 (x2+x4)/2,(y2+y4)/2
site mid+180 cx+crossx(0,0,cos(mid),sin(mid),rx,ry),cy+crossy(0,0,cos(mid),sin(mid),rx,ry)
path
  M x1,y1 A cx,cy,from,sweep L x2,y2 A rx,ry,to,-sweep Z

shape pieWedge
text w*round,h*round,w,h
path
  M 0,h A w,h,180,90 L w,h Z

shape donut
adj adj=25000
d = ss * pin(0, adj, 5e4)/1e5
text ox,oy,w-ox,h-oy
drag d,cy : adj 0..5e4
sites oval
path
  E cx,cy,cx,cy E cx,cy,cx-d,cy-d

shape noSmoking
adj adj=18750
d = ss * pin(0, adj, 5e4)/1e5
rx = cx - d
ry = cy - d
# The bar runs from corner to corner, d wide: half of it covers `half` of
# the inner ellipse's angle at each end.
bar = atan2(h, w)
reach = hypot(crossx(0,0,cos(bar),sin(bar),rx,ry), crossy(0,0,cos(bar),sin(bar),rx,ry))
half = atan2(d/2, reach)
from = bar - half
x = crossx(0,0,cos(from),sin(from),rx,ry)
y = crossy(0,0,cos(from),sin(from),rx,ry)
text ox,oy,w-ox,h-oy
drag d,cy : adj 0..5e4
sites oval
path
  E cx,cy,cx,cy
  M cx+x,cy+y A rx,ry,from,2*half-180 Z
  M cx-x,cy-y A rx,ry,from-180,2*half-180 Z

shape cube
adj adj=25000
d = ss * pin(0, adj, 1e5)/1e5
x = w - d
text 0,d,x,h
drag 0,d : adj 0..1e5
site 270 (d+w)/2,0
site 270 x/2,d
site 180 0,(d+h)/2
site 90 x/2,h
site 0 x,(d+h)/2
site 0 w,(h-d)/2
path noline
  R 0,d,x,h
path noline fill:darkenLess
  M x,d L w,0 w,h-d x,h Z
path noline fill:lightenLess
  M 0,d L d,0 w,0 x,d Z
path fill:none
  M 0,d L d,0 w,0 w,h-d x,h 0,h Z M 0,d L x,d w,0 M x,d L x,h

shape can
adj adj=25000
most = 5e4 * h/ss
d = ss * pin(0, adj, most)/2e5
text 0,2*d,w,h-d
drag cx,2*d : adj 0..most
site 270 cx,2*d
site 270 cx,0
site 180 0,cy
site 90 cx,h
site 0 w,cy
path noline
  M 0,d A cx,d,180,-180 L w,h-d A cx,d,0,180 Z
path noline fill:lighten
  M 0,d A cx,d,180,180 A cx,d,0,180 Z
path fill:none
  M w,d A cx,d,0,180 A cx,d,180,180 L w,h-d A cx,d,0,180 L 0,d

shape lightningBolt
text w*8757/21600,h*7437/21600,w*13917/21600,h*14277/21600
site 270 w*8472/21600,0
site 180 0,h*3890/21600
site 180 w*5022/21600,h*9705/21600
site 180 w*10012/21600,h*14915/21600
site 90 w,h
site 0 w*16577/21600,h*12007/21600
site 0 w*12860/21600,h*6080/21600
path box:21600,21600
  M 8472,0 L 12860,6080 11050,6797 16577,12007 14767,12877 21600,21600
  10012,14915 12222,13987 5022,9705 7602,8382 0,3890 Z

shape heart
text w/6,h/4,w*5/6,h*2/3
site 270 cx,h/4
site 180 0,h/4
site 90 cx,h
site 0 w,h/4
path
  M cx,h/4 C cx+w*10/48,-h/3,cx+w*49/48,h/4,cx,h C cx-w*49/48,h/4,cx-w*10/48,-h/3,cx,h/4 Z

shape sun
adj adj=25000
a = pin(12500, adj, 46875)/1e5
r = 0.5 - a
# A ray's base is `out` from the middle, and `side` to either hand.
out = 0.5 - 0.75*(0.5 - r*0.92388)
side = 0.375 - 0.75*(0.5 - r*0.38268)
u = 0.70710678
p = (out + side)*u
q = (out - side)*u
tip = 0.35353388
t = r * u
text w*(0.5-t),h*(0.5-t),w*(0.5+t),h*(0.5+t)
drag w*a,cy : adj 12500..46875
path
  M w,cy L w*(0.5+out),h*(0.5+side) w*(0.5+out),h*(0.5-side) Z
  M w*(0.5+tip),h*(0.5-tip) L w*(0.5+p),h*(0.5-q) w*(0.5+q),h*(0.5-p) Z
  M cx,0 L w*(0.5+side),h*(0.5-out) w*(0.5-side),h*(0.5-out) Z
  M w*(0.5-tip),h*(0.5-tip) L w*(0.5-q),h*(0.5-p) w*(0.5-p),h*(0.5-q) Z
  M 0,cy L w*(0.5-out),h*(0.5-side) w*(0.5-out),h*(0.5+side) Z
  M w*(0.5-tip),h*(0.5+tip) L w*(0.5-p),h*(0.5+q) w*(0.5-q),h*(0.5+p) Z
  M cx,h L w*(0.5-side),h*(0.5+out) w*(0.5+side),h*(0.5+out) Z
  M w*(0.5+tip),h*(0.5+tip) L w*(0.5+q),h*(0.5+p) w*(0.5+p),h*(0.5+q) Z
  E cx,cy,w*r,h*r

shape moon
adj adj=50000
g = pin(0, adj, 87500)/1e5
# The inner edge is part of an ellipse through the box's right corners and
# (g w, cy), whose middle is at `mid` w.
mid = (2 - g*g)/(1 - g)/2
rx = w * (mid - g)
ry = cy * (mid - g)
from = atan2(-cy, w - w*mid)
c = g * round
y = sqrt(1 - (1-c)*(1-c)) * cy
text w*c,cy-y,w*g,cy+y
drag w*g,cy : adj 0..87500
site 270 w,0
site 180 0,cy
site 90 w,h
site 0 w*g,cy
path
  M w,h A w,cy,90,180 A rx,ry,from,-2*(from+180) Z

shape smileyFace
adj adj=4653
a = pin(-4653, adj, 4653)/1e5
y = h * 16515/21600
text ox,oy,w-ox,h-oy
drag cx,y+h*a : adj -4653..4653
sites oval
path noline
  E cx,cy,cx,cy
path fill:darkenLess
  E w*7340/21600,h*7570/21600,w*1125/21600,h*1125/21600
  E w*14260/21600,h*7570/21600,w*1125/21600,h*1125/21600
path fill:none
  M w*4969/21699,y-h*a Q cx,y+3*h*a,w*16640/21600,y-h*a
path fill:none
  E cx,cy,cx,cy

shape foldedCorner
adj adj=16667
d = ss * pin(0, adj, 5e4)/1e5
text 0,0,w,h-d
drag w-d,h : adj 0..5e4
path noline
  M 0,0 L w,0 w,h-d w-d,h 0,h Z
path noline fill:darkenLess
  M w-d,h L w-d*0.8,h-d*0.8 w,h-d Z
path fill:none
  M w-d,h L w-d*0.8,h-d*0.8 w,h-d w-d,h 0,h 0,0 w,0 w,h-d

shape halfFrame
adj adj1=33333 adj2=33333
most2 = 1e5 * w/ss
x = ss * pin(0, adj2, most2)/1e5
most1 = 1e5 * (h - h*x/w)/ss
y = ss * pin(0, adj1, most1)/1e5
x2 = w - y*w/h
y2 = h - x*h/w
drag x,0 : adj2 0..most2
drag 0,y : adj1 0..most1
site 0 (w+x2)/2,y/2
site 90 x/2,(h+y2)/2
site 180 0,cy
site 270 cx,0
path
  M 0,0 L w,0 x2,y x,y x,y2 0,h Z

shape corner
adj adj1=50000 adj2=50000
most1 = 1e5 * h/ss
most2 = 1e5 * w/ss
x = ss * pin(0, adj2, most2)/1e5
y = h - ss * pin(0, adj1, most1)/1e5
text 0,if(w-h,y,0),if(w-h,w,x),h
drag 0,y : adj1 0..most1
drag x,0 : adj2 0..most2
site 0 w,(y+h)/2
site 90 cx,h
site 180 0,cy
site 270 x/2,0
path
  M 0,0 L x,0 x,y w,y w,h 0,h Z

shape diagStripe
adj adj=50000
a = pin(0, adj, 1e5)/1e5
text 0,0,(w*a+w)/2,(h*a+h)/2
drag 0,h*a : adj 0..1e5
site 0 cx,cy
site 90 0,(h*a+h)/2
site 180 w*a/2,h*a/2
site 270 (w*a+w)/2,0
path
  M 0,h*a L w*a,0 w,0 0,h Z

shape plus
adj adj=25000
c = ss * pin(0, adj, 5e4)/1e5
text if(w-h,0,c),if(w-h,c,0),if(w-h,w,w-c),if(w-h,h-c,h)
drag c,0 : adj 0..5e4
path
  M 0,c L c,c c,0 w-c,0 w-c,c w,c w,h-c w-c,h-c w-c,h c,h c,h-c 0,h-c Z

shape leftBracket
adj adj=8333
most = 5e4 * h/ss
c = ss * pin(0, adj, most)/1e5
text w*round,c*round,w,h-c*round
drag 0,c : adj 0..most
site 90 w,0
site 180 0,cy
site 270 w,h
seg edge
  M w,h A w,c,90,90 L 0,c A w,c,180,90
path noline
  @edge Z
path fill:none
  @edge

shape rightBracket
adj adj=8333
most = 5e4 * h/ss
c = ss * pin(0, adj, most)/1e5
text 0,c*round,w-w*round,h-c*round
drag w,c : adj 0..most
site 270 0,0
site 90 0,h
site 0 w,cy
seg edge
  M 0,0 A w,c,270,90 L w,h-c A w,c,0,90
path noline
  @edge Z
path fill:none
  @edge

shape leftBrace
adj adj1=8333 adj2=50000
b = pin(0, adj2, 1e5)
most = min(1e5 - b, b)/2 * h/ss
c = ss * pin(0, adj1, most)/1e5
y = h * b/1e5
text w-cx*(1-round),c*round,w,h-c*round
drag cx,c : adj1 0..most
drag 0,y : adj2 0..1e5
site 90 w,0
site 180 0,y
site 270 w,h
seg edge
  M w,h A cx,c,90,90 L cx,y+c A cx,c,0,-90 A cx,c,90,-90 L cx,c A cx,c,180,90
path noline
  @edge Z
path fill:none
  @edge

shape rightBrace
adj adj1=8333 adj2=50000
b = pin(0, adj2, 1e5)
most = min(1e5 - b, b)/2 * h/ss
c = ss * pin(0, adj1, most)/1e5
y = h * b/1e5
text 0,c*round,cx*(1-round),h-c*round
drag cx,c : adj1 0..most
drag w,y : adj2 0..1e5
site 270 0,0
site 0 w,y
site 90 0,h
seg edge
  M 0,0 A cx,c,270,90 L cx,y-c A cx,c,180,-90 A cx,c,270,-90 L cx,h-c A cx,c,0,90
path noline
  @edge Z
path fill:none
  @edge

shape bracketPair
adj adj=16667
c = ss * pin(0, adj, 5e4)/1e5
i = c * round
text i,i,w-i,h-i
drag 0,c : adj 0..5e4
path noline
  M 0,c A c,c,180,90 L w-c,0 A c,c,270,90 L w,h-c A c,c,0,90 L c,h A c,c,90,90 Z
path fill:none
  M c,h A c,c,90,90 L 0,c A c,c,180,90 M w-c,0 A c,c,270,90 L w,h-c A c,c,0,90

shape bracePair
adj adj=8333
c = ss * pin(0, adj, 25000)/1e5
i = c * round
text c+i,c+i,w-c-i,h-i
drag 0,c : adj 0..25000
seg left
  M 2*c,h A c,c,90,90 L c,cy+c A c,c,0,-90 A c,c,90,-90 L c,c A c,c,180,90
path noline
  @left L w-2*c,0 A c,c,270,90 L w-c,cy-c A c,c,180,-90 A c,c,270,-90 L w-c,h-c A c,c,0,90 Z
path fill:none
  @left M w-2*c,0 A c,c,270,90 L w-c,cy-c A c,c,180,-90 A c,c,270,-90 L w-c,h-c A c,c,0,90

shape irregularSeal1
text w*4627/21600,h*6320/21600,w*16702/21600,h*13937/21600
site 270 w*14522/21600,0
site 180 0,h*8615/21600
site 90 w*8485/21600,h
site 0 w,h*13290/21600
path box:21600,21600
  M 10800,5800 L 14522,0 14155,5325 18380,4457 16702,7315 21097,8137 17607,10475
  21600,13290 16837,12942 18145,18095 14020,14457 13247,19737 10532,14935 8485,21600
  7715,15627 4762,17617 5667,13937 135,14587 3722,11775 0,8615 4627,7617 370,2295
  7312,6320 8352,2295 Z

shape irregularSeal2
text w*5372/21600,h*6382/21600,w*14640/21600,h*15935/21600
site 270 w*9722/21600,h*1887/21600
site 180 0,h*12877/21600
site 90 w*11612/21600,h*18842/21600
site 0 w,h*6645/21600
path box:21600,21600
  M 11462,4342 L 14790,0 14525,5777 18007,3172 16380,6532 21600,6645 16985,9402
  18270,11290 16380,12310 18877,15632 14640,14350 14942,17370 12180,15935 11612,18842
  9872,17370 8700,19712 7527,18125 4917,21600 4805,18240 1285,17825 3330,15370
  0,12877 3935,11592 1172,8270 5372,7817 4502,3625 8550,6382 9722,1887 Z

shape gear6
adj adj1=15000 adj2=3526
tooth = ss * pin(0, adj1, 20000)/1e5
slant = ss * pin(0, adj2, 5358)/1e5
rx = cx - tooth
ry = cy - tooth
half = atan2(tooth/2 + slant/2, min(rx, ry))
text cx-rx*cos(30+half),cy-ry*sin(30+half),cx+rx*cos(30+half),cy+ry*sin(30+half)
site 330 cx+rx*cos(330)*cos(half)+tooth*ry*cos(330)/hypot(ry*cos(330),rx*sin(330)),cy+ry*sin(330)*cos(half)+tooth*rx*sin(330)/hypot(ry*cos(330),rx*sin(330))
site 30 cx+rx*cos(30)*cos(half)+tooth*ry*cos(30)/hypot(ry*cos(30),rx*sin(30)),cy+ry*sin(30)*cos(half)+tooth*rx*sin(30)/hypot(ry*cos(30),rx*sin(30))
site 90 cx+rx*cos(90)*cos(half)+tooth*ry*cos(90)/hypot(ry*cos(90),rx*sin(90)),cy+ry*sin(90)*cos(half)+tooth*rx*sin(90)/hypot(ry*cos(90),rx*sin(90))
site 150 cx+rx*cos(150)*cos(half)+tooth*ry*cos(150)/hypot(ry*cos(150),rx*sin(150)),cy+ry*sin(150)*cos(half)+tooth*rx*sin(150)/hypot(ry*cos(150),rx*sin(150))
site 210 cx+rx*cos(210)*cos(half)+tooth*ry*cos(210)/hypot(ry*cos(210),rx*sin(210)),cy+ry*sin(210)*cos(half)+tooth*rx*sin(210)/hypot(ry*cos(210),rx*sin(210))
site 270 cx+rx*cos(270)*cos(half)+tooth*ry*cos(270)/hypot(ry*cos(270),rx*sin(270)),cy+ry*sin(270)*cos(half)+tooth*rx*sin(270)/hypot(ry*cos(270),rx*sin(270))
path
  G 6,cx,cy,rx,ry,tooth,slant,half,-30

shape gear9
adj adj1=10000 adj2=1763
tooth = ss * pin(0, adj1, 20000)/1e5
slant = ss * pin(0, adj2, 2679)/1e5
rx = cx - tooth
ry = cy - tooth
half = atan2(tooth/2 + slant/2, min(rx, ry))
text cx-rx*cos(50-half),cy-ry*sin(50-half),cx+rx*cos(50-half),cy+ry*sin(30+half)
site 310 cx+rx*cos(310)*cos(half)+tooth*ry*cos(310)/hypot(ry*cos(310),rx*sin(310)),cy+ry*sin(310)*cos(half)+tooth*rx*sin(310)/hypot(ry*cos(310),rx*sin(310))
site 350 cx+rx*cos(350)*cos(half)+tooth*ry*cos(350)/hypot(ry*cos(350),rx*sin(350)),cy+ry*sin(350)*cos(half)+tooth*rx*sin(350)/hypot(ry*cos(350),rx*sin(350))
site 30 cx+rx*cos(30)*cos(half)+tooth*ry*cos(30)/hypot(ry*cos(30),rx*sin(30)),cy+ry*sin(30)*cos(half)+tooth*rx*sin(30)/hypot(ry*cos(30),rx*sin(30))
site 70 cx+rx*cos(70)*cos(half)+tooth*ry*cos(70)/hypot(ry*cos(70),rx*sin(70)),cy+ry*sin(70)*cos(half)+tooth*rx*sin(70)/hypot(ry*cos(70),rx*sin(70))
site 110 cx+rx*cos(110)*cos(half)+tooth*ry*cos(110)/hypot(ry*cos(110),rx*sin(110)),cy+ry*sin(110)*cos(half)+tooth*rx*sin(110)/hypot(ry*cos(110),rx*sin(110))
site 150 cx+rx*cos(150)*cos(half)+tooth*ry*cos(150)/hypot(ry*cos(150),rx*sin(150)),cy+ry*sin(150)*cos(half)+tooth*rx*sin(150)/hypot(ry*cos(150),rx*sin(150))
site 190 cx+rx*cos(190)*cos(half)+tooth*ry*cos(190)/hypot(ry*cos(190),rx*sin(190)),cy+ry*sin(190)*cos(half)+tooth*rx*sin(190)/hypot(ry*cos(190),rx*sin(190))
site 230 cx+rx*cos(230)*cos(half)+tooth*ry*cos(230)/hypot(ry*cos(230),rx*sin(230)),cy+ry*sin(230)*cos(half)+tooth*rx*sin(230)/hypot(ry*cos(230),rx*sin(230))
site 270 cx+rx*cos(270)*cos(half)+tooth*ry*cos(270)/hypot(ry*cos(270),rx*sin(270)),cy+ry*sin(270)*cos(half)+tooth*rx*sin(270)/hypot(ry*cos(270),rx*sin(270))
path
  G 9,cx,cy,rx,ry,tooth,slant,half,-50

shape funnel
d = ss/20
from = atan2(h/4*sin(8), cx*cos(8))
x1 = crossx(0,0,cos(180-from),sin(180-from),cx,h/4)
y1 = crossy(0,0,cos(180-from),sin(180-from),cx,h/4)
x2 = crossx(0,0,cos(from),sin(from),w/8,h/16)
y2 = crossy(0,0,cos(from),sin(from),w/8,h/16)
site 270 cx,0
site 180 cx+x1,h/4+y1
site 90 cx,h
site 0 cx-x1,h/4+y1
path
  M cx+x1,h/4+y1 A cx,h/4,180-from,180+2*from L cx+x2,h-h/16+y2 A w/8,h/16,from,180-2*from Z
  E cx,h/4,cx-d,h/4-d

shape cornerTabs
d = hypot(w, h)/20
text d,d,w-d,h-d
site 0 w,0
site 0 w,h
site 90 0,h
site 90 w,h
site 180 0,0
site 180 0,h
site 270 0,0
site 270 w,0
path
  M 0,0 L d,0 0,d Z
  M 0,h-d L d,h 0,h Z
  M w-d,0 L w,0 w,d Z
  M w,h-d L w,h w-d,h Z

shape squareTabs
d = hypot(w, h)/20
text d,d,w-d,h-d
site 0 w,0
site 0 w,h
site 90 0,h
site 90 w,h
site 180 0,0
site 180 0,h
site 270 0,0
site 270 w,0
path
  R 0,0,d,d R 0,h-d,d,h R w-d,0,w,d R w-d,h-d,w,h

shape plaqueTabs
d = hypot(w, h)/20
text d,d,w-d,h-d
site 0 w,0
site 0 w,h
site 90 0,h
site 90 w,h
site 180 0,0
site 180 0,h
site 270 0,0
site 270 w,0
path
  M 0,0 L d,0 A d,d,0,90 Z
  M 0,h-d A d,d,270,90 L 0,h Z
  M w,0 L w,d A d,d,90,90 Z
  M w-d,h A d,d,180,90 L w,h Z

shape chartPlus
path noline
  R 0,0,w,h
path fill:none
  M cx,0 L cx,h M 0,cy L w,cy

shape chartX
path noline
  R 0,0,w,h
path fill:none
  M 0,0 L w,h M 0,h L w,0

shape chartStar
path noline
  R 0,0,w,h
path fill:none
  M 0,0 L w,h M 0,h L w,0 M cx,0 L cx,h
