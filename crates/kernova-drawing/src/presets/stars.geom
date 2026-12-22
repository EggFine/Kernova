# Stars, ribbons, scrolls and waves.

# A star's inner points lie on an ellipse whose size is the adjustment, half
# of the outer one's at 25000.

shape star4
adj adj=12500
k = pin(0, adj, 5e4)/5e4
text cx-cx*k*cos(45),cy-cy*k*cos(45),cx+cx*k*cos(45),cy+cy*k*cos(45)
drag cx,cy-cy*k : adj 0..5e4
path
  S 4,cx,cy,cx,cy,cx*k,cy*k,-90

shape star5
adj adj=19098 hf=105146 vf=110557
k = pin(0, adj, 5e4)/5e4
rx = cx * hf/1e5
ry = cy * vf/1e5
my = cy * vf/1e5
text cx-rx*k*cos(18),my-ry*k*sin(54),cx+rx*k*cos(18),my+ry*k
drag cx,my-ry*k : adj 0..5e4
site 270 cx,0
site 180 cx-rx*cos(18),my-ry*sin(18)
site 90 cx-rx*cos(54),my+ry*sin(54)
site 90 cx+rx*cos(54),my+ry*sin(54)
site 0 cx+rx*cos(18),my-ry*sin(18)
path
  S 5,cx,my,rx,ry,rx*k,ry*k,-90

shape star6
adj adj=28868 hf=115470
k = pin(0, adj, 5e4)/5e4
rx = cx * hf/1e5
text cx-rx*k,cy-cy*k*sin(60),cx+rx*k,cy+cy*k*sin(60)
drag cx,cy-cy*k : adj 0..5e4
site 0 cx+rx*cos(30),h/4
site 0 cx+rx*cos(30),h*0.75
site 90 cx,h
site 180 cx-rx*cos(30),h*0.75
site 180 cx-rx*cos(30),h/4
site 270 cx,0
path
  S 6,cx,cy,rx,cy,rx*k,cy*k,-90

shape star7
adj adj=34601 hf=102572 vf=105210
k = pin(0, adj, 5e4)/5e4
rx = cx * hf/1e5
ry = cy * vf/1e5
my = cy * vf/1e5
p = 360/14
text cx-rx*k*sin(5*p),my-ry*k*cos(p),cx+rx*k*sin(5*p),my-ry*k*cos(5*p)
drag cx,my-ry*k : adj 0..5e4
site 0 cx+rx*sin(2*p),my-ry*cos(2*p)
site 0 cx+rx*sin(4*p),my-ry*cos(4*p)
site 90 cx+rx*sin(6*p),my-ry*cos(6*p)
site 90 cx-rx*sin(6*p),my-ry*cos(6*p)
site 180 cx-rx*sin(4*p),my-ry*cos(4*p)
site 180 cx-rx*sin(2*p),my-ry*cos(2*p)
site 270 cx,0
path
  S 7,cx,my,rx,ry,rx*k,ry*k,-90

shape star8
adj adj=37500
k = pin(0, adj, 5e4)/5e4
text cx-cx*k*cos(22.5),cy-cy*k*cos(22.5),cx+cx*k*cos(22.5),cy+cy*k*cos(22.5)
drag cx,cy-cy*k : adj 0..5e4
site 0 w,cy
site 0 cx+cx*cos(45),cy+cy*cos(45)
site 90 cx,h
site 90 cx-cx*cos(45),cy+cy*cos(45)
site 180 0,cy
site 180 cx-cx*cos(45),cy-cy*cos(45)
site 270 cx,0
site 270 cx+cx*cos(45),cy-cy*cos(45)
path
  S 8,cx,cy,cx,cy,cx*k,cy*k,-90

shape star10
adj adj=42533 hf=105146
k = pin(0, adj, 5e4)/5e4
rx = cx * hf/1e5
text cx-rx*k*cos(36),cy-cy*k*sin(36),cx+rx*k*cos(36),cy+cy*k*sin(36)
drag cx,cy-cy*k : adj 0..5e4
site 0 cx+rx*cos(18),cy-cy*sin(18)
site 0 cx+rx*cos(18),cy+cy*sin(18)
site 90 cx+rx*cos(54),cy+cy*sin(54)
site 90 cx,h
site 90 cx-rx*cos(54),cy+cy*sin(54)
site 180 cx-rx*cos(18),cy+cy*sin(18)
site 180 cx-rx*cos(18),cy-cy*sin(18)
site 270 cx-rx*cos(54),cy-cy*sin(54)
site 270 cx,0
site 270 cx+rx*cos(54),cy-cy*sin(54)
path
  S 10,cx,cy,rx,cy,rx*k,cy*k,-90

shape star12
adj adj=37500
k = pin(0, adj, 5e4)/5e4
text cx-cx*k*cos(45),cy-cy*k*cos(45),cx+cx*k*cos(45),cy+cy*k*cos(45)
drag cx,cy-cy*k : adj 0..5e4
site 0 cx+cx*cos(30),cy-cy*sin(30)
site 0 w,cy
site 0 cx+cx*cos(30),cy+cy*sin(30)
site 90 cx+cx*cos(60),cy+cy*sin(60)
site 90 cx,h
site 90 cx-cx*cos(60),cy+cy*sin(60)
site 180 cx-cx*cos(30),cy+cy*sin(30)
site 180 0,cy
site 180 cx-cx*cos(30),cy-cy*sin(30)
site 270 cx-cx*cos(60),cy-cy*sin(60)
site 270 cx,0
site 270 cx+cx*cos(60),cy-cy*sin(60)
path
  S 12,cx,cy,cx,cy,cx*k,cy*k,-90

shape star16
adj adj=37500
k = pin(0, adj, 5e4)/5e4
text cx-cx*k*cos(45),cy-cy*k*cos(45),cx+cx*k*cos(45),cy+cy*k*cos(45)
drag cx,cy-cy*k : adj 0..5e4
sites star 16
path
  S 16,cx,cy,cx,cy,cx*k,cy*k,-90

shape star24
adj adj=37500
k = pin(0, adj, 5e4)/5e4
text cx-cx*k*cos(45),cy-cy*k*cos(45),cx+cx*k*cos(45),cy+cy*k*cos(45)
drag cx,cy-cy*k : adj 0..5e4
sites star 24
path
  S 24,cx,cy,cx,cy,cx*k,cy*k,-90

shape star32
adj adj=37500
k = pin(0, adj, 5e4)/5e4
text cx-cx*k*cos(45),cy-cy*k*cos(45),cx+cx*k*cos(45),cy+cy*k*cos(45)
drag cx,cy-cy*k : adj 0..5e4
sites star 32
path
  S 32,cx,cy,cx,cy,cx*k,cy*k,-90

# Ribbons: a band across the middle, folded back at each side to the tails.

shape ribbon
adj adj1=16667 adj2=50000
a = pin(0, adj1, 33333)/1e5
b = pin(25000, adj2, 75000)/1e5
q = w/32
r = h * a/4
y1 = h * a/2
y2 = h * a
y4 = h - y2
x2 = cx - w*b/2
x9 = w - x2
x3 = x2 + q
x5 = x2 + 4*q
x4 = x5 - q
text x2,y2,x9,h
drag cx,y2 : adj1 0..33333
drag x2,0 : adj2 25000..75000
site 270 cx,y2
site 180 w/8,y4/2
site 90 cx,h
site 0 w-w/8,y4/2
seg edge
  M 0,0 L x4,0 A q,r,270,180 L x3,y1 A q,r,270,-180 L w-x3,y2 A q,r,90,-180
  L w-x4,y1 A q,r,90,180 L w,0 w-w/8,y4/2 w,y4 x9,y4 x9,h-r A q,r,0,90
  L x3,h A q,r,90,90 L x2,y4 0,y4 w/8,y4/2 Z
path noline
  @edge
path noline fill:darkenLess
  M x5,r A q,r,0,90 L x3,y1 A q,r,270,-180 L x5,y2 Z
  M w-x5,r A q,r,180,-90 L w-x3,y1 A q,r,270,180 L w-x5,y2 Z
path fill:none
  @edge M x5,r L x5,y2 M w-x5,y2 L w-x5,r M x2,y4 L x2,y2-r M x9,y2-r L x9,y4

shape ribbon2
adj adj1=16667 adj2=50000
a = pin(0, adj1, 33333)/1e5
b = pin(25000, adj2, 75000)/1e5
q = w/32
r = h * a/4
y1 = h - h*a/2
y2 = h - h*a
y4 = h * a
ym = (y4 + h)/2
x2 = cx - w*b/2
x9 = w - x2
x3 = x2 + q
x5 = x2 + 4*q
x4 = x5 - q
text x2,0,x9,y2
drag cx,y2 : adj1 0..33333
drag x2,h : adj2 25000..75000
site 270 cx,0
site 180 w/8,ym
site 90 cx,y2
site 0 w-w/8,ym
seg edge
  M 0,h L x4,h A q,r,90,-180 L x3,y1 A q,r,90,180 L w-x3,y2 A q,r,270,180
  L w-x4,y1 A q,r,270,-180 L w,h w-w/8,ym w,y4 x9,y4 x9,r A q,r,0,-90
  L x3,0 A q,r,270,-90 L x2,y4 0,y4 w/8,ym Z
path noline
  @edge
path noline fill:darkenLess
  M x5,h-r A q,r,0,-90 L x3,y1 A q,r,90,180 L x5,y2 Z
  M w-x5,h-r A q,r,180,90 L w-x3,y1 A q,r,90,-180 L w-x5,y2 Z
path fill:none
  @edge M x5,y2 L x5,h-r M w-x5,h-r L w-x5,y2 M x2,y2+r L x2,y4 M x9,y4 L x9,y2+r

# The curved ribbons follow parabolas, `4 d (x/w) (1 - x/w)` deep.

shape ellipseRibbon
adj adj1=25000 adj2=50000 adj3=12500
a1 = pin(0, adj1, 1e5)
a2 = pin(25000, adj2, 75000)
least3 = max(0, a1 - (1e5 - a1)/2)
a3 = pin(least3, adj3, a1)
x2 = cx - w*a2/2e5
x3 = x2 + w/8
d = h * a3/1e5
k = 4 * d/w
fall = h*a1/1e5
rest = h - fall
low = fall - d
y1 = k * (x3 - x3*x3/w)
e = k * (x2 - x2*x2/w)
y3 = e + low
cy3 = d + low - y3 + d + low
y2 = (d*14/16 + rest)/2
y7 = y1 + low
text x2,fall,w-x2,y3+rest
drag cx,fall : adj1 0..1e5
drag x2,h : adj2 25000..75000
drag 0,h-d : adj3 least3..a1
site 270 cx,fall
site 180 w/8,y2
site 90 cx,h
site 0 w-w/8,y2
seg edge
  M 0,0 Q x3/2,k*x3/2,x3,y1 L x2,y3 Q cx,cy3,w-x2,y3 L w-x3,y1 Q w-x3/2,k*x3/2,w,0
  L w-w/8,y2 w,rest Q w-x2/2,k*x2/2+rest,w-x2,e+rest L w-x2,y3+rest
  Q cx,cy3+rest,x2,y3+rest L x2,e+rest Q x2/2,k*x2/2+rest,0,rest L w/8,y2 Z
path noline
  @edge
path noline fill:darkenLess
  M x3,y7 L x3,y1 x2,y3 Q cx,cy3,w-x2,y3 L w-x3,y1 w-x3,y7 Q cx,2*fall-y7,x3,y7 Z
path fill:none
  @edge M x2,e+rest L x2,y3 M w-x2,y3 L w-x2,e+rest M x3,y1 L x3,y7 M w-x3,y7 L w-x3,y1

shape ellipseRibbon2
adj adj1=25000 adj2=50000 adj3=12500
a1 = pin(0, adj1, 1e5)
a2 = pin(25000, adj2, 75000)
least3 = max(0, a1 - (1e5 - a1)/2)
a3 = pin(least3, adj3, a1)
x2 = cx - w*a2/2e5
x3 = x2 + w/8
d = h * a3/1e5
k = 4 * d/w
fall = h*a1/1e5
rest = h - fall
low = fall - d
y1 = k * (x3 - x3*x3/w)
e = k * (x2 - x2*x2/w)
y3 = e + low
cy3 = d + low - y3 + d + low
y2 = (d*14/16 + rest)/2
y7 = y1 + low
text x2,h-y3-rest,w-x2,h-fall
drag cx,h-fall : adj1 0..1e5
drag x2,0 : adj2 25000..75000
drag 0,d : adj3 least3..a1
site 270 cx,0
site 180 w/8,h-y2
site 90 cx,h-fall
site 0 w-w/8,h-y2
seg edge
  M 0,h Q x3/2,h-k*x3/2,x3,h-y1 L x2,h-y3 Q cx,h-cy3,w-x2,h-y3 L w-x3,h-y1
  Q w-x3/2,h-k*x3/2,w,h L w-w/8,h-y2 w,h-rest
  Q w-x2/2,h-k*x2/2-rest,w-x2,h-e-rest L w-x2,h-y3-rest
  Q cx,h-cy3-rest,x2,h-y3-rest L x2,h-e-rest Q x2/2,h-k*x2/2-rest,0,h-rest L w/8,h-y2 Z
path noline
  @edge
path noline fill:darkenLess
  M x3,h-y7 L x3,h-y1 x2,h-y3 Q cx,h-cy3,w-x2,h-y3 L w-x3,h-y1 w-x3,h-y7
  Q cx,h-2*fall+y7,x3,h-y7 Z
path fill:none
  @edge M x2,h-e-rest L x2,h-y3 M w-x2,h-y3 L w-x2,h-e-rest M x3,h-y1 L x3,h-y7
  M w-x3,h-y7 L w-x3,h-y1

shape leftRightRibbon
adj adj1=50000 adj2=50000 adj3=16667
a3 = pin(0, adj3, 33333)
most1 = 1e5 - a3
a1 = pin(0, adj1, most1)
q = w/32
most2 = 1e5 * (cx - q)/ss
x1 = ss * pin(0, adj2, most2)/1e5
d1 = h * a1/2e5
d2 = h * a3/2e5
r = ss * a3/4e5
top = cy - d2 - d1
tip = top + d1
back = 2*tip - top
text x1,top,w-x1,h-top
drag w-x1,h-back : adj1 0..most1
drag x1,0 : adj2 0..most2
drag cx,h-back : adj3 0..33333
site 0 w,h-tip
site 90 w-x1,h
site 90 x1,2*tip
site 180 0,tip
site 270 x1,0
site 270 w-x1,h-2*tip
seg edge
  M 0,tip L x1,0 x1,top cx,top A q,r,270,180 A q,r,270,-180 L w-x1,h-back
  w-x1,h-2*tip w,h-tip w-x1,h w-x1,h-top cx,h-top A q,r,90,90 L cx-q,back
  x1,back x1,2*tip Z
path noline
  @edge
path noline fill:darkenLess
  M cx+q,top+r A q,r,0,90 A q,r,270,-180 L cx+q,h-back Z
path fill:none
  @edge M cx+q,top+r L cx+q,h-back M cx-q,h-back-r L cx-q,back

shape verticalScroll
adj adj=12500
c = ss * pin(0, adj, 25000)/1e5
r = c/2
q = c/4
x4 = 2*c
x6 = w - c
text c,c,x6,h-r
drag 0,h-c : adj 0..25000
site 270 cx,0
site 180 c,cy
site 90 cx,h
site 0 x6,cy
path noline
  M r,h A r,r,90,-90 L r,h-r A q,q,90,-180 L c,h-c c,r A r,r,180,90 L w-r,0
  A r,r,270,180 L x6,c x6,h-r A r,r,0,90 Z
  M x4,r A r,r,0,90 A q,q,90,180 Z
path noline fill:darkenLess
  M x4,r A r,r,0,90 A q,q,90,180 Z
  M c,h-r A r,r,0,270 A q,q,270,180 Z
path fill:none
  M c,h-c L c,r A r,r,180,90 L w-r,0 A r,r,270,180 L x6,c x6,h-r A r,r,0,90 L r,h
  A r,r,90,180 Z
  M 1.5*c,0 A r,r,270,180 A q,q,90,180 L x4,r
  M x6,c L 1.5*c,c
  M r,h-c A q,q,270,180 L c,h-r
  M r,h A r,r,90,-90 L c,h-c

shape horizontalScroll
adj adj=12500
c = ss * pin(0, adj, 25000)/1e5
r = c/2
q = c/4
y6 = h - c
text c,c,w-r,y6
drag c,0 : adj 0..25000
site 270 cx,c
site 180 0,cy
site 90 cx,y6
site 0 w,cy
path noline
  M w,r A r,r,0,90 L w-r,r A q,q,0,180 L w-c,c r,c A r,r,270,-90 L 0,h-r
  A r,r,180,-180 L c,y6 w-r,y6 A r,r,90,-90 Z
  M r,2*c A r,r,90,-90 A q,q,0,-180 Z
path noline fill:darkenLess
  M r,2*c A r,r,90,-90 A q,q,0,-180 Z
  M w-r,c A r,r,90,-270 A q,q,180,-180 Z
path fill:none
  M 0,1.5*c A r,r,180,90 L w-c,c w-c,r A r,r,180,180 L w,y6-r A r,r,0,90 L c,y6
  c,h-r A r,r,0,180 Z
  M w-c,c L w-r,c A r,r,90,-90
  M w-r,c L w-r,r A q,q,0,180
  M r,2*c L r,1.5*c A q,q,180,180 A r,r,0,180
  M c,1.5*c L c,y6

shape wave
adj adj1=12500 adj2=0
a1 = pin(0, adj1, 20000)/1e5
a2 = pin(-10000, adj2, 10000)/1e5
y1 = h * a1
d = y1 * 10/3
y4 = h - y1
slip = 2 * w * a2
x2 = max(0, -slip)
x5 = w - max(0, slip)
p = (x5 - x2)/3
x6 = max(0, slip)
x10 = w - max(0, -slip)
text max(x2, x6),2*y1,min(x5, x10),h-2*y1
drag 0,y1 : adj1 0..20000
drag cx+w*a2,h : adj2 -10000..10000
site 270 cx-w*a2,y1
site 180 abs(w*a2),cy
site 90 cx+w*a2,y4
site 0 w-abs(w*a2),cy
path
  M x2,y1 C x2+p,y1-d,x2+2*p,y1+d,x5,y1 L x10,y4
  C x6+2*p,y4+d,x6+p,y4-d,x6,y4 Z

shape doubleWave
adj adj1=6250 adj2=0
a1 = pin(0, adj1, 12500)/1e5
a2 = pin(-10000, adj2, 10000)/1e5
y1 = h * a1
d = y1 * 10/3
y4 = h - y1
slip = 2 * w * a2
x2 = max(0, -slip)
x8 = w - max(0, slip)
p = (x8 - x2)/6
x9 = max(0, slip)
x15 = w - max(0, -slip)
text max(x2, x9),2*y1,min(x8, x15),h-2*y1
drag 0,y1 : adj1 0..12500
drag cx+w*a2,h : adj2 -10000..10000
site 270 cx-w*a2,y1
site 180 abs(w*a2),cy
site 90 cx+w*a2,y4
site 0 w-abs(w*a2),cy
path
  M x2,y1 C x2+p,y1-d,x2+2*p,y1+d,x2+3*p,y1 C x2+4*p,y1-d,x2+5*p,y1+d,x8,y1
  L x15,y4 C x9+5*p,y4+d,x9+4*p,y4-d,x9+3*p,y4 C x9+2*p,y4+d,x9+p,y4-d,x9,y4 Z
