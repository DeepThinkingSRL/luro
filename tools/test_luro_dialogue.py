import unittest
from luro_dialogue import direct

class DialogueTests(unittest.TestCase):
    def setUp(self):
        self.cast = [dict(target=n, keys=[dict(time=0, position=p)]) for n,p in [('A',[-1,0.85,4.8]),('B',[1.3,0.85,2.3])]]
        self.lines = [dict(time=t,speaker=n) for t,n in [(0,'A'),(0.4,'B'),(2,'B'),(3,'Narrator'),(4,'A')]]

    def test_continuity(self):
        shot = direct(self.cast,self.lines,6)
        self.assertEqual(shot['cuts'],[2,4])
        self.assertEqual(shot['cameras'][-1]['time'],6)
        self.assertTrue(all(k['distance']>=1 for k in shot['lens']['focus']))
        self.assertTrue(all(a['time']<b['time'] for a,b in zip(shot['cameras'],shot['cameras'][1:])))
        self.assertTrue(all(2.3*(k['camera_pos'][2]-4.8)+2.5*(k['camera_pos'][0]+1)>0 for k in shot['cameras']))

    def test_invalid_speakers_and_motion(self):
        with self.assertRaises(ValueError): direct(self.cast,[dict(time=0,speaker='Other')],6)
        self.cast[0]['keys'].append(dict(time=2,position=[3,1,0]))
        with self.assertRaises(ValueError): direct(self.cast,self.lines,6)

if __name__=='__main__':
    unittest.main()
